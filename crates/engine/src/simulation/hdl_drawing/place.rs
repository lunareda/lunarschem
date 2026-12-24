// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the parts of a drawn schematic go, and its wires.
//!
//! Signals run from left to right. Each part stands in a column to the right of what drives it, a net that
//! passes a column gets a lane there, and between two columns each net turns in a track of its own.
//! What would make the drawing hard to read is not wired but named on both ends: loops back through a
//! register, clocks, and nets that go to many places or far.

use std::collections::{BTreeMap, BTreeSet};

/// Everything stands on this grid.
pub(super) const GRID: i64 = 10;
/// A net that goes to more places than this is named.
const MOST_SINKS: usize = 6;
/// A net that goes over more columns than this is named.
const MOST_COLUMNS: usize = 4;
/// Rounds of moving the parts towards what they are connected to.
const ROUNDS: usize = 16;
/// Space between two parts in a column.
const GAP: i64 = 20;

/// A point on the sheet.
pub(super) type At = (i64, i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// A signal comes in from the left.
    In,
    /// A signal goes out to the right.
    Out,
    /// Always named.
    Other,
}

#[derive(Debug, Clone)]
pub(super) struct Pin {
    pub net: usize,
    pub side: Side,
    /// From the middle of the part.
    pub at: At,
}

/// A part and one of its pins, by number.
type PinOf = (usize, usize);
/// The height at which a net leaves a column, and where it arrives in the next: at a pin, or to go on.
type Way = (i64, Vec<(i64, Option<PinOf>)>);

/// Where a part has to stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stand {
    First,
    Last,
    Between,
}

/// A part, by its outline from its middle.
#[derive(Debug, Clone)]
pub(super) struct Part {
    pub left: i64,
    pub right: i64,
    pub top: i64,
    pub bottom: i64,
    pub pins: Vec<Pin>,
    /// A loop may be cut behind it.
    pub holds: bool,
    pub stand: Stand,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Net {
    /// It is never wired, as a clock is not.
    pub named: bool,
    /// The room its name takes beside a pin.
    pub width: i64,
    /// Its name stands at the pin that drives it.
    pub shown: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Placed {
    pub at: Vec<At>,
    /// The net and the ends of each wire.
    pub wires: Vec<(usize, At, At)>,
    /// Pins that take their net's name: the part and the pin.
    pub named: Vec<(usize, usize)>,
}

/// The parts in their columns, before they have a place.
struct Columns {
    of: Vec<usize>,
    count: usize,
    /// For each net that is wired: the part and pin that drives it, and those it goes to.
    wired: BTreeMap<usize, (PinOf, Vec<PinOf>)>,
}

/// Something in a column: a part, or a net that passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Part(usize),
    Lane(usize),
}

/// Place `parts` and wire `nets`.
pub(super) fn place(parts: &[Part], nets: &[Net]) -> Placed {
    let mut named: BTreeSet<usize> = (0..nets.len())
        .filter(|n| nets.get(*n).is_some_and(|n| n.named))
        .collect();
    loop {
        let columns = columns(parts, &named);
        match draw(parts, nets, &columns) {
            Ok(placed) => return placed,
            // Two nets are in each other's way: one of them is named instead. Each round names one more.
            Err(net) => {
                named.insert(net);
            }
        }
    }
}

/// The groups of parts that reach each other, by number.
fn loops(count: usize, next: &[Vec<usize>]) -> Vec<usize> {
    // Tarjan's algorithm with a stack of its own, as a chain of parts can be long.
    let mut group = vec![usize::MAX; count];
    let (mut seen, mut low) = (vec![usize::MAX; count], vec![0usize; count]);
    let (mut stack, mut on) = (Vec::new(), vec![false; count]);
    let (mut clock, mut groups) = (0usize, 0usize);
    for root in 0..count {
        if seen.get(root) != Some(&usize::MAX) {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        while let Some((part, step)) = work.pop() {
            if step == 0 {
                set(&mut seen, part, clock);
                set(&mut low, part, clock);
                clock += 1;
                stack.push(part);
                set(&mut on, part, true);
            }
            let to = next.get(part).and_then(|next| next.get(step)).copied();
            if let Some(to) = to {
                work.push((part, step + 1));
                if get(&seen, to) == usize::MAX {
                    work.push((to, 0));
                } else if get(&on, to) {
                    let least = get(&low, part).min(get(&seen, to));
                    set(&mut low, part, least);
                }
                continue;
            }
            if get(&low, part) == get(&seen, part) {
                while let Some(member) = stack.pop() {
                    set(&mut on, member, false);
                    set(&mut group, member, groups);
                    if member == part {
                        break;
                    }
                }
                groups += 1;
            }
            if let Some(&(above, _)) = work.last() {
                let least = get(&low, above).min(get(&low, part));
                set(&mut low, above, least);
            }
        }
    }
    group
}

fn get<T: Copy + Default>(list: &[T], at: usize) -> T {
    list.get(at).copied().unwrap_or_default()
}

fn set<T>(list: &mut [T], at: usize, value: T) {
    if let Some(slot) = list.get_mut(at) {
        *slot = value;
    }
}

/// Give each part a column, and find what can be wired.
fn columns(parts: &[Part], named: &BTreeSet<usize>) -> Columns {
    let mut drives: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    let mut takes: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (p, part) in parts.iter().enumerate() {
        for (i, pin) in part.pins.iter().enumerate() {
            match pin.side {
                Side::In => takes.entry(pin.net).or_default().push((p, i)),
                Side::Out => drives.entry(pin.net).or_default().push((p, i)),
                Side::Other => {}
            }
        }
    }
    let mut wired = BTreeMap::new();
    for (net, from) in drives {
        let to = takes.remove(&net).unwrap_or_default();
        if let ([driver], false) = (from.as_slice(), named.contains(&net))
            && !to.is_empty()
            && to.len() <= MOST_SINKS
        {
            wired.insert(net, (*driver, to));
        }
    }
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); parts.len()];
    for ((from, _), to) in wired.values() {
        if let Some(next) = next.get_mut(*from) {
            next.extend(to.iter().map(|(part, _)| *part));
        }
    }
    let group = loops(parts.len(), &next);
    let holds = |p: usize| parts.get(p).is_some_and(|part| part.holds);
    // A loop is cut behind a register; one without a register is cut where it is closed below.
    for (from, to) in next.iter_mut().enumerate() {
        to.retain(|to| get(&group, from) != get(&group, *to) || (!holds(from) && from != *to));
    }
    let order = forward(&next);
    let stand = |p: usize| parts.get(p).map_or(Stand::Between, |part| part.stand);
    let mut of: Vec<usize> = (0..parts.len())
        .map(|p| usize::from(stand(p) != Stand::First))
        .collect();
    let mut place = vec![0usize; parts.len()];
    for (at, part) in order.iter().enumerate() {
        set(&mut place, *part, at);
    }
    for from in &order {
        for to in next.get(*from).into_iter().flatten() {
            if get(&place, *to) > get(&place, *from) {
                let after = get(&of, *to).max(get(&of, *from) + 1);
                set(&mut of, *to, after);
            }
        }
    }
    // What nothing drives, such as a register in a loop, stands right before what it drives.
    let mut driven = vec![false; parts.len()];
    for to in next.iter().flatten() {
        set(&mut driven, *to, true);
    }
    for part in order.iter().rev() {
        let after = next
            .get(*part)
            .into_iter()
            .flatten()
            .map(|to| get(&of, *to))
            .min();
        if let Some(after) =
            after.filter(|_| !get(&driven, *part) && stand(*part) == Stand::Between)
        {
            set(&mut of, *part, after.saturating_sub(1).max(1));
        }
    }
    let last = of.iter().copied().max().unwrap_or(0);
    let others = (0..parts.len()).filter(|p| stand(*p) != Stand::Last);
    let end = others.map(|p| get(&of, p) + 1).max().unwrap_or(0).max(last);
    for part in 0..parts.len() {
        if stand(part) == Stand::Last {
            set(&mut of, part, end);
        }
    }
    let count = of.iter().copied().max().map_or(0, |last| last + 1);
    // Only what goes forward, and not far, is wired.
    wired.retain(|_, ((from, _), to)| {
        let start = get(&of, *from);
        to.retain(|(part, _)| {
            let end = get(&of, *part);
            end > start && end - start <= MOST_COLUMNS
        });
        !to.is_empty()
    });
    Columns { of, count, wired }
}

/// The parts so that each stands behind what drives it, but for loops.
fn forward(next: &[Vec<usize>]) -> Vec<usize> {
    let mut out = Vec::with_capacity(next.len());
    let mut seen = vec![false; next.len()];
    for root in 0..next.len() {
        let mut work = vec![(root, 0usize)];
        while let Some((part, step)) = work.pop() {
            if step == 0 {
                if get(&seen, part) {
                    continue;
                }
                set(&mut seen, part, true);
            }
            match next.get(part).and_then(|next| next.get(step)) {
                Some(to) => {
                    work.push((part, step + 1));
                    work.push((*to, 0));
                }
                None => out.push(part),
            }
        }
    }
    out.reverse();
    out
}

/// An item with its place in its column.
#[derive(Debug, Clone, Copy)]
struct Slot {
    item: Item,
    top: i64,
    bottom: i64,
    y: i64,
}

fn round(value: f64) -> i64 {
    // A place on a sheet of some hundred parts.
    #[allow(clippy::cast_possible_truncation)]
    let steps = (value / GRID as f64).round() as i64;
    steps.saturating_mul(GRID)
}

/// Move the items of a column as near as can be to the places in `want`, in that order.
fn settle(column: &mut [Slot], want: &BTreeMap<usize, f64>) {
    let mut order: Vec<(f64, Slot)> = column
        .iter()
        .enumerate()
        .map(|(i, slot)| (want.get(&i).copied().unwrap_or(slot.y as f64), *slot))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Each item keeps its distance from the one above. Without that distance the best places are
    // means of neighbours that want to pass each other.
    let mut offset = 0i64;
    let mut offsets = Vec::with_capacity(order.len());
    let mut groups: Vec<(f64, usize)> = Vec::new();
    for (i, (want, slot)) in order.iter().enumerate() {
        if let Some((_, before)) = i.checked_sub(1).and_then(|i| order.get(i)) {
            let lanes = matches!((before.item, slot.item), (Item::Lane(_), Item::Lane(_)));
            let gap = if lanes { GRID } else { GAP };
            offset += before.bottom - slot.top + gap;
        }
        offsets.push(offset);
        groups.push((want - offset as f64, 1));
        while let [.., (a, n), (b, m)] = groups.as_slice() {
            if a <= b {
                break;
            }
            let count = n + m;
            let mean = (a * *n as f64 + b * *m as f64) / count as f64;
            groups.truncate(groups.len() - 2);
            groups.push((mean, count));
        }
    }
    let places = groups
        .iter()
        .flat_map(|(mean, count)| std::iter::repeat_n(*mean, *count));
    let placed = order.into_iter().zip(places).zip(offsets);
    for (slot, (((_, new), mean), offset)) in column.iter_mut().zip(placed) {
        *slot = Slot {
            y: round(mean) + offset,
            ..new
        };
    }
}

type Ends = BTreeMap<usize, Way>;

/// Place the columns and draw the wires. The net to name instead, when two are in each other's way.
fn draw(parts: &[Part], nets: &[Net], columns: &Columns) -> Result<Placed, usize> {
    let mut slots: Vec<Vec<Slot>> = vec![Vec::new(); columns.count];
    for (p, part) in parts.iter().enumerate() {
        if let Some(column) = slots.get_mut(get(&columns.of, p)) {
            column.push(Slot {
                item: Item::Part(p),
                top: part.top,
                bottom: part.bottom,
                y: 0,
            });
        }
    }
    let far = |net: usize| {
        let (_, to) = columns.wired.get(&net)?;
        to.iter().map(|(part, _)| get(&columns.of, *part)).max()
    };
    for (net, ((from, _), _)) in &columns.wired {
        for column in get(&columns.of, *from) + 1..far(*net).unwrap_or(0) {
            if let Some(column) = slots.get_mut(column) {
                column.push(Slot {
                    item: Item::Lane(*net),
                    top: 0,
                    bottom: 0,
                    y: 0,
                });
            }
        }
    }
    let none = BTreeMap::new();
    slots.iter_mut().for_each(|column| settle(column, &none));
    for round in 0..ROUNDS {
        let back = round % 2 == 1;
        let count = slots.len();
        for step in 1..count {
            let column = if back { count - 1 - step } else { step };
            let want = wanted(parts, columns, &slots, column, back);
            if let Some(column) = slots.get_mut(column) {
                settle(column, &want);
            }
        }
    }
    wires(parts, nets, columns, &slots)
}

/// Where the items of `column` would stand straight across from what they are connected to on the left, or,
/// going `back`, on the right.
fn wanted(
    parts: &[Part],
    columns: &Columns,
    slots: &[Vec<Slot>],
    column: usize,
    back: bool,
) -> BTreeMap<usize, f64> {
    let beside = if back {
        column.checked_add(1)
    } else {
        column.checked_sub(1)
    };
    let beside = beside
        .and_then(|c| slots.get(c))
        .map_or(&[][..], Vec::as_slice);
    // The places where each net touches the column beside.
    let mut touch: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
    let wired = |net: usize, part: usize, pin: usize| {
        columns
            .wired
            .get(&net)
            .is_some_and(|(from, to)| *from == (part, pin) || to.contains(&(part, pin)))
    };
    for slot in beside {
        match slot.item {
            Item::Lane(net) => touch.entry(net).or_default().push(slot.y),
            Item::Part(p) => {
                let side = if back { Side::In } else { Side::Out };
                let pins = parts.get(p).map_or(&[][..], |part| &part.pins);
                for (i, pin) in pins.iter().enumerate() {
                    if pin.side == side && wired(pin.net, p, i) {
                        touch.entry(pin.net).or_default().push(slot.y + pin.at.1);
                    }
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for (i, slot) in slots.get(column).into_iter().flatten().enumerate() {
        let mut sum = 0.0;
        let mut count = 0.0;
        let mut add = |net: usize, own: i64| {
            for y in touch.get(&net).into_iter().flatten() {
                sum += (y - own) as f64;
                count += 1.0;
            }
        };
        match slot.item {
            Item::Lane(net) => add(net, 0),
            Item::Part(p) => {
                let side = if back { Side::Out } else { Side::In };
                let pins = parts.get(p).map_or(&[][..], |part| &part.pins);
                for (n, pin) in pins.iter().enumerate() {
                    if pin.side == side && wired(pin.net, p, n) {
                        add(pin.net, pin.at.1);
                    }
                }
            }
        }
        if count > 0.0 {
            out.insert(i, sum / count);
        }
    }
    out
}

fn wires(
    parts: &[Part],
    nets: &[Net],
    columns: &Columns,
    slots: &[Vec<Slot>],
) -> Result<Placed, usize> {
    let mut out = Placed {
        at: vec![(0, 0); parts.len()],
        ..Placed::default()
    };
    let is_wired = |part: usize, pin: usize, net: usize| {
        columns
            .wired
            .get(&net)
            .is_some_and(|(from, to)| *from == (part, pin) || to.contains(&(part, pin)))
    };
    // A pin that is not wired, or whose net goes on under its name, shows the name.
    let mut room = vec![(0i64, 0i64); columns.count];
    let mut apart = BTreeSet::new();
    // A port that a wire goes to shows the name already.
    let at_port: BTreeSet<usize> = columns
        .wired
        .iter()
        .filter(|(_, (_, to))| {
            to.iter()
                .any(|(p, _)| parts.get(*p).is_some_and(|p| p.stand == Stand::Last))
        })
        .map(|(net, _)| *net)
        .collect();
    for (p, part) in parts.iter().enumerate() {
        let pins = part.pins.iter().enumerate();
        let pins = pins.filter(|(i, pin)| pin.side != Side::Out && !is_wired(p, *i, pin.net));
        apart.extend(pins.map(|(_, pin)| pin.net));
    }
    for (p, part) in parts.iter().enumerate() {
        for (i, pin) in part.pins.iter().enumerate() {
            let net = nets.get(pin.net).cloned().unwrap_or_default();
            let wired = is_wired(p, i, pin.net);
            let shown = wired
                && pin.side == Side::Out
                && (apart.contains(&pin.net) || net.shown && !at_port.contains(&pin.net));
            if !wired || shown {
                if part.stand == Stand::Between {
                    out.named.push((p, i));
                }
                if let Some(room) = room.get_mut(get(&columns.of, p)) {
                    match pin.side {
                        Side::In => room.0 = room.0.max(net.width),
                        Side::Out => room.1 = room.1.max(net.width),
                        Side::Other => {}
                    }
                }
            }
        }
    }
    let up = |value: i64| {
        value
            .div_euclid(GRID)
            .saturating_add(1)
            .saturating_mul(GRID)
    };
    // Where each net that is under way was left: its last turn.
    let mut left_at: BTreeMap<usize, i64> = BTreeMap::new();
    let mut x = 0i64;
    for (c, column) in slots.iter().enumerate() {
        let outline = |side: fn(&Part) -> i64| {
            let in_column = column.iter().filter_map(|slot| match slot.item {
                Item::Part(p) => parts.get(p).map(side),
                Item::Lane(_) => None,
            });
            in_column.max().unwrap_or(0)
        };
        let middle = x + up(outline(|part| -part.left));
        for slot in column {
            if let Item::Part(p) = slot.item {
                set(&mut out.at, p, (middle, slot.y));
            }
        }
        let start = middle + up(outline(|part| part.right));
        let ends = ends(parts, columns, column, slots.get(c + 1));
        for net in ends.keys() {
            if let Some(((from, pin), _)) = columns.wired.get(net)
                && get(&columns.of, *from) == c
                && let Some(pin) = parts.get(*from).and_then(|part| part.pins.get(*pin))
            {
                left_at.insert(*net, middle + pin.at.0);
            }
        }
        let tracks = tracks(&ends)?;
        let next_outline =
            slots
                .get(c + 1)
                .into_iter()
                .flatten()
                .filter_map(|slot| match slot.item {
                    Item::Part(p) => parts.get(p).map(|part| -part.left),
                    Item::Lane(_) => None,
                });
        let first = start + up(get(&room, c).1);
        let step = if tracks.len() > 8 { GRID } else { 2 * GRID };
        let count = i64::try_from(tracks.len()).unwrap_or(0);
        let end = first + (count + 1) * step + up(get(&room, c + 1).0);
        let next_middle = end + up(next_outline.max().unwrap_or(0));
        for (net, (y, to)) in &ends {
            let from = left_at.get(net).copied().unwrap_or(start);
            let pin_x = |(part, pin): (usize, usize)| {
                let pin = parts.get(part).and_then(|part| part.pins.get(pin));
                next_middle + pin.map_or(0, |pin| pin.at.0)
            };
            let Some(track) = tracks.iter().position(|n| n == net) else {
                // Straight across.
                if let [(_, Some(pin))] = to.as_slice() {
                    out.wires.push((*net, (from, *y), (pin_x(*pin), *y)));
                    left_at.remove(net);
                }
                continue;
            };
            let turn = first + (i64::try_from(track).unwrap_or(0) + 1) * step;
            out.wires.push((*net, (from, *y), (turn, *y)));
            let heights = to.iter().map(|(y, _)| *y).chain([*y]);
            let (top, bottom) =
                heights.fold((*y, *y), |(top, bottom), y| (top.min(y), bottom.max(y)));
            out.wires.push((*net, (turn, top), (turn, bottom)));
            left_at.remove(net);
            for (y, pin) in to {
                match pin {
                    Some(pin) => out.wires.push((*net, (turn, *y), (pin_x(*pin), *y))),
                    None => {
                        left_at.insert(*net, turn);
                    }
                }
            }
        }
        x = end;
    }
    Ok(out)
}

/// Where the nets between a column and the next leave and arrive.
fn ends(parts: &[Part], columns: &Columns, column: &[Slot], next: Option<&Vec<Slot>>) -> Ends {
    let mut out = Ends::new();
    for slot in column {
        match slot.item {
            Item::Lane(net) => {
                out.insert(net, (slot.y, Vec::new()));
            }
            Item::Part(p) => {
                let pins = parts.get(p).map_or(&[][..], |part| &part.pins);
                for (i, pin) in pins.iter().enumerate() {
                    if columns
                        .wired
                        .get(&pin.net)
                        .is_some_and(|(from, _)| *from == (p, i))
                    {
                        out.insert(pin.net, (slot.y + pin.at.1, Vec::new()));
                    }
                }
            }
        }
    }
    for slot in next.into_iter().flatten() {
        match slot.item {
            Item::Lane(net) => {
                if let Some((_, to)) = out.get_mut(&net) {
                    to.push((slot.y, None));
                }
            }
            Item::Part(p) => {
                let pins = parts.get(p).map_or(&[][..], |part| &part.pins);
                for (i, pin) in pins.iter().enumerate() {
                    if columns
                        .wired
                        .get(&pin.net)
                        .is_some_and(|(_, to)| to.contains(&(p, i)))
                        && let Some((_, to)) = out.get_mut(&pin.net)
                    {
                        to.push((slot.y + pin.at.1, Some((p, i))));
                    }
                }
            }
        }
    }
    out.retain(|_, (_, to)| !to.is_empty());
    out
}

/// The nets that turn between two columns, from left to right.
///
/// Where one net leaves at the height at which another arrives, the first has to turn first, or they would
/// touch. The net to name when that goes round in a circle.
fn tracks(ends: &Ends) -> Result<Vec<usize>, usize> {
    let straight = |(y, to): &Way| to.iter().all(|(end, _)| end == y);
    let mut left: BTreeMap<usize, &Way> = ends
        .iter()
        .filter(|(_, ends)| !straight(ends))
        .map(|(net, ends)| (*net, ends))
        .collect();
    let mut out = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let waits = |net: &usize, to: &[(i64, Option<PinOf>)]| {
            left.iter()
                .any(|(other, (y, _))| other != net && to.iter().any(|(end, _)| end == y))
        };
        // Going down, the lowest turns first, and going up the highest: so they do not cross.
        let turn = |(y, to): &Way| {
            let down = to.iter().map(|(end, _)| end - y).sum::<i64>() > 0;
            if down { (0, -y) } else { (1, *y) }
        };
        let free = left.iter().filter(|(net, (_, to))| !waits(net, to));
        let next = free.min_by_key(|(_, ends)| turn(ends)).map(|(net, _)| *net);
        let Some(next) = next else {
            return Err(left.keys().next().copied().unwrap_or_default());
        };
        left.remove(&next);
        out.push(next);
    }
    Ok(out)
}
