// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a layout together with the PDK it is drawn for.
//!
//! The rules of another PDK look at other layers, so they find nothing wrong with a layout: the
//! check would call it clean. The layout itself says which PDK it needs, by the `tech` line of a
//! `.mag` file or by the layer numbers of a GDSII file.

use ferrolayout::tech::builtin::same_family;
use ferrolayout::{Layout, TechMap, mag::MAX_MAG_BYTES, parse_mag};

use crate::files::{LayoutFormat, LayoutSource, load_layout};
use crate::pdk::{Pdk, find_pdk, installed_pdks};
use crate::{ToolHost, VerifyError};

/// A layout and the PDK to check it with.
#[derive(Debug, Clone)]
pub struct OpenedLayout {
    pub source: LayoutSource,
    pub layout: Layout,
    pub pdk: Pdk,
}

/// Which PDK to use.
#[derive(Debug, Clone, Copy, Default)]
pub struct PdkChoice<'a> {
    /// The PDK asked for. A layout drawn for another one is refused.
    pub name: Option<&'a str>,
    /// The project's PDK, taken before `$PDK` when the layout suits it.
    pub project: Option<&'a str>,
    /// The folder of the PDKs; `$PDK_ROOT` by default.
    pub root: Option<&'a str>,
}

/// What a layout says about the PDK it is drawn for.
enum DrawnFor {
    /// Magic's technology, which is the PDK's name.
    Tech(String),
    /// Layer numbers of this PDK family.
    Family(&'static str),
    Unknown,
}

impl DrawnFor {
    fn suits(&self, pdk: &str) -> bool {
        match self {
            Self::Tech(tech) => tech == pdk,
            // A PDK of no known family may well use the same layer numbers.
            Self::Family(family) => same_family(family, pdk) || !same_family(pdk, pdk),
            Self::Unknown => true,
        }
    }

    /// Whether the layout is known to be drawn for `pdk`.
    fn names(&self, pdk: &str) -> bool {
        match self {
            Self::Tech(tech) => tech == pdk,
            Self::Family(family) => same_family(family, pdk),
            Self::Unknown => false,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Tech(tech) => tech,
            Self::Family(family) => family,
            Self::Unknown => "",
        }
    }
}

/// Read the layout at `path` and find its PDK: the one asked for, or else the project's, `$PDK`
/// or an installed one that the layout is drawn for.
///
/// # Errors
/// When the layout cannot be read, or no installed PDK, or more than one, suits it.
pub fn open_layout(
    host: &dyn ToolHost,
    path: &str,
    choice: PdkChoice<'_>,
) -> Result<OpenedLayout, VerifyError> {
    let source = LayoutSource::find(host, path)?;
    if source.format == LayoutFormat::Mag {
        let top = host.read_file(&source.path, MAX_MAG_BYTES)?;
        let tech = parse_mag(&String::from_utf8_lossy(&top))?.tech;
        let drawn = if tech.is_empty() {
            DrawnFor::Unknown
        } else {
            DrawnFor::Tech(tech)
        };
        let pdk = choose(host, choice, &drawn)?;
        let layout = load_layout(host, &source, Some(&pdk))?;
        return Ok(OpenedLayout {
            source,
            layout,
            pdk,
        });
    }
    let layout = load_layout(host, &source, None)?;
    with_pdk(host, source, layout, choice)
}

/// Find the PDK of a GDSII `layout` that is open already.
///
/// # Errors
/// When no installed PDK, or more than one, suits it.
pub fn with_pdk(
    host: &dyn ToolHost,
    source: LayoutSource,
    layout: Layout,
    choice: PdkChoice<'_>,
) -> Result<OpenedLayout, VerifyError> {
    let drawn = TechMap::new(&layout, &[])
        .profile
        .map_or(DrawnFor::Unknown, DrawnFor::Family);
    let pdk = choose(host, choice, &drawn)?;
    Ok(OpenedLayout {
        source,
        layout,
        pdk,
    })
}

fn choose(
    host: &dyn ToolHost,
    choice: PdkChoice<'_>,
    drawn: &DrawnFor,
) -> Result<Pdk, VerifyError> {
    let wrong = |pdk: &str| {
        VerifyError::Invalid(format!(
            "the layout is drawn for `{}`, not for PDK `{pdk}`",
            drawn.label()
        ))
    };
    if let Some(name) = choice.name {
        let pdk = find_pdk(host, Some(name), choice.root)?;
        return if drawn.suits(&pdk.name) {
            Ok(pdk)
        } else {
            Err(wrong(&pdk.name))
        };
    }
    let (_, installed) = installed_pdks(host, choice.root)?;
    let project = choice.project.filter(|p| installed.iter().any(|i| i == p));
    let usual = find_pdk(host, project, choice.root);
    if let Ok(pdk) = &usual
        && drawn.suits(&pdk.name)
    {
        return usual;
    }
    let fitting: Vec<&str> = installed
        .iter()
        .map(String::as_str)
        .filter(|name| drawn.names(name))
        .collect();
    match (fitting.as_slice(), usual) {
        ([only], _) => find_pdk(host, Some(only), choice.root),
        ([], Ok(pdk)) => Err(wrong(&pdk.name)),
        ([], Err(e)) => Err(e),
        (many, _) => Err(VerifyError::Invalid(format!(
            "which PDK? the layout is drawn for `{}`; pass `pdk` as one of: {}",
            drawn.label(),
            many.join(", ")
        ))),
    }
}
