// SPDX-License-Identifier: GPL-3.0-or-later
//! Building and drawing a frame of the layout view: fit, list the shapes in view, run the
//! analyses, and paint everything in order.

#[allow(clippy::wildcard_imports)] // the view's own types and limits
use super::*;

impl<'a> LayoutView<'a> {
    pub fn new(layout: &'a Layout, hierarchy: &'a Hierarchy, cell: &'a str) -> Self {
        Self {
            layout,
            hierarchy,
            cell,
            styles: &[],
            markers: &[],
            style: LayoutViewStyle::default(),
        }
    }

    /// Layer names, colours and order from a layer properties file.
    pub fn styles(mut self, styles: &'a [LayerStyle]) -> Self {
        self.styles = styles;
        self
    }

    /// Markers in database units of the shown cell.
    pub fn markers(mut self, markers: &'a [MarkerShape]) -> Self {
        self.markers = markers;
        self
    }

    pub fn style(mut self, style: LayoutViewStyle) -> Self {
        self.style = style;
        self
    }

    /// Draw the view in all the room left, and follow the pointer and keyboard.
    pub fn show(self, ui: &mut Ui, state: &mut LayoutViewState) -> LayoutViewResponse {
        let mut noop = NoopControlSink;
        self.show_with_sink(ui, state, &mut noop)
    }

    /// Draw the view and register its interactive canvas rect with a host [`ControlSink`].
    pub fn show_with_sink(
        self,
        ui: &mut Ui,
        state: &mut LayoutViewState,
        sink: &mut dyn ControlSink,
    ) -> LayoutViewResponse {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        sink.register_rect("layout.view", rect);
        let identity = Identity::of(self.layout, self.cell);
        if state.identity.as_ref() != Some(&identity) {
            state.start_over();
            state.identity = Some(identity);
            state.fit_pending = true;
        }
        // What the layers are depends on the layout and on the names in its layer properties.
        let tech_key = (
            std::ptr::from_ref(self.styles).cast::<()>() as usize,
            self.styles.len(),
        );
        if state.tech.is_none() || state.tech_key != Some(tech_key) {
            let tech = TechMap::new(self.layout, self.styles);
            if !state.mode_chosen {
                state.mode = default_mode(&tech);
            }
            state.tech = Some(tech);
            state.tech_key = Some(tech_key);
            state.mode_applied = None;
        }
        if state.mode_applied != Some(state.mode)
            && let Some(tech) = &state.tech
        {
            state.hidden = hidden_for(self.layout, self.styles, tech, state.mode);
            state.mode_applied = Some(state.mode);
        }
        let whole = self
            .layout
            .cell_position(self.cell)
            .and_then(|i| self.hierarchy.bbox(i));
        if (state.fit_pending || state.scale <= 0.0)
            && let Some(b) = whole
        {
            state.fit_to(b, rect, 1.05);
            state.fit_pending = false;
        }
        if let Some([x0, y0, x1, y1]) = state.pending_um.take() {
            let to_dbu = 1.0 / self.layout.dbu_um.max(f64::MIN_POSITIVE);
            let place = [x0 * to_dbu, y0 * to_dbu, x1 * to_dbu, y1 * to_dbu];
            let b = BBox {
                x0: place[0].min(place[2]),
                y0: place[1].min(place[3]),
                x1: place[0].max(place[2]),
                y1: place[1].max(place[3]),
            };
            // A point or a thin edge still gets some room around it.
            let room = (b.width().max(b.height()) * 4.0).max(2.0 / self.layout.dbu_um.max(1e-9));
            let grown = BBox {
                x0: b.x0 - room,
                y0: b.y0 - room,
                x1: b.x1 + room,
                y1: b.y1 + room,
            };
            state.fit_to(grown, rect, 1.0);
            state.highlight = Some(place);
        }
        self.follow_input(ui, &response, rect, state);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, self.style.background);
        if state.show_grid && state.scale > 0.0 {
            paint_grid(
                &painter,
                rect,
                state.visible(rect),
                self.layout.dbu_um,
                state.scale,
                &self.style,
            );
        }
        let error = self.refresh(rect, state).err();
        let truncated = state.cache.as_ref().is_some_and(|c| c.truncated);
        if let (Some(cache), Some(tech)) = (state.cache.as_mut(), state.tech.as_ref()) {
            let tol = 4.0 / state.scale.max(f64::MIN_POSITIVE);
            let mut found = std::mem::take(&mut cache.found);
            found.update(cache, tech, &state.analysis, &state.hidden, tol);
            cache.found = found;
        }
        {
            let LayoutViewState {
                center,
                scale,
                cache,
                stipples,
                tech,
                focus,
                hover_focus,
                ..
            } = state;
            if let (Some(cache), Some(tech)) = (cache.as_ref(), tech.as_ref()) {
                let focus = hover_focus.or(*focus);
                let net_shown = cache.found.net().is_some();
                let weight = |layer: LayerId| {
                    let w = focus_weight(tech, focus, layer);
                    if net_shown { w * 0.35 } else { w }
                };
                self.paint_shapes(
                    ui.ctx(),
                    &painter,
                    rect,
                    *center,
                    *scale,
                    stipples,
                    &cache.tess,
                    &weight,
                );
            }
        }
        if let Some(sel) = &state.selected
            && sel.points.len() >= 2
        {
            let pts: Vec<Pos2> = sel
                .points
                .iter()
                .map(|&p| state.to_screen(rect, p))
                .collect();
            painter.add(Shape::closed_line(
                pts,
                Stroke::new(2.5_f32, self.style.accent),
            ));
        }
        let info = self.paint_analysis(&painter, rect, state, response.hover_pos());
        if state.show_markers {
            self.paint_markers(&painter, rect, state);
        }
        if let Some([x0, y0, x1, y1]) = state.highlight {
            let a = state.to_screen(rect, (x0, y0));
            let b = state.to_screen(rect, (x1, y1));
            let r = Rect::from_two_pos(a, b).expand(4.0);
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(2.0_f32, self.style.marker),
                StrokeKind::Outside,
            );
        }
        if let (Some(start), Some(end)) =
            (state.box_zoom_start, ui.input(|i| i.pointer.interact_pos()))
        {
            paint_box_zoom(&painter, start, end, &self.style);
        }
        let draft_end = if state.ruler.active {
            state
                .snap_preview
                .or_else(|| response.hover_pos().map(|p| state.to_layout(rect, p)))
        } else {
            None
        };
        paint_rulers(
            &painter,
            |pt| state.to_screen(rect, pt),
            self.layout.dbu_um,
            &self.style,
            &state.ruler,
            draft_end,
            state.snap_preview,
        );
        if state.scale > 0.0 {
            paint_scale_bar(&painter, rect, self.layout.dbu_um, state.scale, &self.style);
        }
        let info = self
            .paint_section(&painter, rect, state, response.hover_pos())
            .or(info);
        let hover_um = response.hover_pos().filter(|_| state.scale > 0.0).map(|p| {
            let (x, y) = state.to_layout(rect, p);
            (x * self.layout.dbu_um, y * self.layout.dbu_um)
        });
        // The layer list sets this again next frame while the pointer is over a layer.
        state.hover_focus = None;
        LayoutViewResponse {
            response,
            hover_um,
            truncated,
            error,
            info,
        }
    }

    /// List the shapes again when the view has left the listed part or the zoom moved a lot.
    fn refresh(&self, rect: Rect, state: &mut LayoutViewState) -> Result<(), String> {
        let view = state.visible(rect);
        let with_conductors = state.analysis.needs_conductors();
        let with_devices = state.analysis.show_gates;
        let fresh = state.cache.as_ref().is_some_and(|c| {
            let ratio = state.scale / c.scale;
            c.hidden == state.hidden
                && c.max_depth == state.max_depth
                && c.mode == state.mode
                && c.with_conductors == with_conductors
                && c.with_devices == with_devices
                && (0.6..=1.7).contains(&ratio)
                && c.region.x0 <= view.x0
                && c.region.y0 <= view.y0
                && c.region.x1 >= view.x1
                && c.region.y1 >= view.y1
        });
        if fresh {
            return Ok(());
        }
        let (w, h) = (view.width(), view.height());
        let region = BBox {
            x0: view.x0 - w / 2.0,
            y0: view.y0 - h / 2.0,
            x1: view.x1 + w / 2.0,
            y1: view.y1 + h / 2.0,
        };
        let options = DisplayOptions {
            region: Some(region),
            min_size: MIN_CELL_PX / state.scale,
            // Hidden layers must not use up the item budget, except those an analysis needs.
            layers: (!state.hidden.is_empty()).then(|| {
                let needed = |id: LayerId| {
                    let role = state.tech.as_ref().map_or(LayerRole::Other, |t| t.role(id));
                    (with_conductors && role.conducts())
                        || (with_devices
                            && matches!(
                                role,
                                LayerRole::Diffusion
                                    | LayerRole::Poly
                                    | LayerRole::Implant
                                    | LayerRole::Well
                            ))
                };
                (0..self.layout.layers.len())
                    .filter_map(|i| u32::try_from(i).ok().map(LayerId))
                    .filter(|&id| !state.hidden.contains(&id) || needed(id))
                    .collect()
            }),
            max_items: MAX_ITEMS,
            max_depth: state.max_depth,
        };
        let list = match build_display(self.layout, self.hierarchy, self.cell, &options) {
            Ok(list) => list,
            Err(e) => {
                state.cache = None;
                return Err(e.to_string());
            }
        };
        let paints = state.tech.as_ref().map_or_else(Vec::new, |tech| {
            layer_paints(self.layout, self.styles, tech, state.mode)
        });
        let origin = ((region.x0 + region.x1) / 2.0, (region.y0 + region.y1) / 2.0);
        let tess = tessellate(&list, &paints, &state.hidden, origin);
        let truncated = list.truncated;
        let index = SpatialIndex::for_display(&list);
        state.cache = Some(Cache {
            region,
            scale: state.scale,
            hidden: state.hidden.clone(),
            max_depth: state.max_depth,
            mode: state.mode,
            with_conductors,
            with_devices,
            list,
            found: analysis::Found::default(),
            index,
            tess,
            truncated,
        });
        Ok(())
    }
}
