// SPDX-License-Identifier: GPL-3.0-or-later
//! The part that loads a PDK's transistor models. A schematic with a PDK's parts but without that part
//! fails in ngspice with "unknown subckt", which does not say what is missing.

use crate::Session;

/// The symbol that loads the models, in the folder of the PDK's parts.
const CORNER: &str = "corner.sym";
/// What is wrong when a run fails because [`Session::missing_corner_part`] is missing.
pub const NO_MODELS: &str = "The design does not load the models of its PDK";

/// What to do about a run that failed with `log`, when `part` is the design's
/// [`Session::missing_corner_part`]: `None` when it failed for another reason.
#[must_use]
pub fn place_corner_part(part: Option<&str>, log: &str) -> Option<String> {
    let part = part.filter(|_| log.contains("unknown subckt"))?;
    Some(format!(
        "{NO_MODELS}. Place the part `{part}` in the schematic"
    ))
}

impl Session {
    /// The part to add so that the parts in `deck` have their models, such as
    /// `sky130_fd_pr/corner.sym`: `None` when the deck loads a library already, or when the PDK in use has
    /// no such part.
    #[must_use]
    pub fn missing_corner_part(&self, deck: &str) -> Option<String> {
        let words = |line: &str| line.trim_start().to_ascii_lowercase();
        let loads = |line: &str| {
            let line = words(line);
            line.starts_with(".lib") || line.starts_with(".inc")
        };
        if deck.lines().any(loads) {
            return None;
        }
        let provider = self.library_provider.as_deref()?;
        let corners = provider.entries().iter().filter_map(|entry| {
            let folder = entry.id.strip_suffix(CORNER)?.strip_suffix('/')?;
            Some((entry.id.as_str(), folder.rsplit('/').next()?))
        });
        // SKY130 names its models by the folder of their symbols: `sky130_fd_pr__nfet_01v8`.
        let uses = |family: &str| {
            let model = format!(" {}__", family.to_ascii_lowercase());
            let mut parts = deck.lines().map(words).filter(|l| l.starts_with('x'));
            parts.any(|line| line.contains(&model))
        };
        let mut wanted = corners.filter(|(_, family)| !family.is_empty() && uses(family));
        wanted.next().map(|(id, _)| id.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    use serde_json::json;

    use super::place_corner_part;
    use crate::sim::test_fixtures::{MockSimBackend, sample_ascii_multiplot};
    use crate::{LEFT_OUT, NativeLibraryProvider, Session};

    /// A folder with the two symbols of the SKY130 PDK that the tests use, removed at the end.
    struct Pdk(PathBuf);

    impl Pdk {
        fn new() -> Result<Self, std::io::Error> {
            let name = format!("lunarschem-corner-part-{}", std::process::id());
            let pdk = Self(std::env::temp_dir().join(name));
            let parts = pdk.0.join("sky130A/libs.tech/xschem/sky130_fd_pr");
            fs::create_dir_all(&parts)?;
            let head = "v {xschem version=3.4.8 file_version=1.2}\nG {}\n";
            let tail = "\nV {}\nS {}\nE {}\n";
            let pins = "B 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\nB 5 17.5 -2.5 22.5 2.5 {name=S dir=inout}\n";
            let nfet = "K {type=nmos\nformat=\"@spiceprefix@name @pinlist sky130_fd_pr__nfet_01v8\"\ntemplate=\"name=M1 spiceprefix=X\"}";
            let corner = "K {type=netlist_commands\ntemplate=\"name=CORNER corner=tt\"\nformat=\".lib sky130.lib.spice @corner\"}";
            fs::write(
                parts.join("nfet_01v8.sym"),
                format!("{head}{nfet}{tail}{pins}"),
            )?;
            fs::write(parts.join("corner.sym"), format!("{head}{corner}{tail}"))?;
            Ok(pdk)
        }
    }

    impl Drop for Pdk {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_design_without_its_models_is_told_which_part_loads_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let pdk = Pdk::new()?;
        let folder = [pdk.0.clone()];
        let provider = NativeLibraryProvider::discover_with_env(None, None, &folder, None);
        let mut s = Session::new();
        s.set_library_provider(Some(Arc::new(provider)));
        s.set_sim_backend(Some(Box::new(MockSimBackend {
            raw: sample_ascii_multiplot().into_bytes(),
        })));
        s.execute(
            "sch.instance.place",
            &json!({ "symbol": "sky130_fd_pr/nfet_01v8.sym" }),
        )?;
        let deck = |s: &mut Session| -> Result<String, Box<dyn std::error::Error>> {
            let prepared = s.execute("sim.prepare", &json!({}))?;
            Ok(prepared["deck"].as_str().ok_or("no deck")?.to_owned())
        };

        let without = deck(&mut s)?;
        assert!(without.contains("sky130_fd_pr__nfet_01v8"), "{without}");
        let part = s.missing_corner_part(&without).ok_or("nothing to add")?;
        assert_eq!(part, "sky130_fd_pr/corner.sym");
        let failed = "Error: unknown subckt: xm1 0 sky130_fd_pr__nfet_01v8";
        let told = place_corner_part(Some(&part), failed).ok_or("not told")?;
        assert!(told.contains(&part), "{told}");
        assert_eq!(place_corner_part(Some(&part), "ngspice not found"), None);
        // Models from a line that the user wrote are models too.
        assert_eq!(
            s.missing_corner_part(&format!("{without}\n.include my.spice\n")),
            None
        );
        assert_eq!(
            s.missing_corner_part("* no PDK part\nR1 a 0 1k\n.end\n"),
            None
        );

        s.execute(
            "sch.instance.place",
            &json!({ "symbol": part, "name_in_use": "next" }),
        )?;
        let with = deck(&mut s)?;
        assert!(with.contains(".lib sky130.lib.spice tt"), "{with}");
        assert_eq!(s.missing_corner_part(&with), None);
        s.execute("sim.run", &json!({ "analysis": "op" }))?;

        // Without the PDK, the results would be those of a circuit without the transistor.
        s.set_library_provider(None);
        let prepared = s.execute("sim.prepare", &json!({}))?;
        assert_eq!(
            prepared["diagnostics"][0]["severity"], "error",
            "{prepared}"
        );
        let run = s.execute("sim.run", &json!({ "analysis": "op" }));
        let error = run.err().ok_or("a run without its transistor")?.to_string();
        assert!(
            error.contains(LEFT_OUT) && error.contains("PDK_ROOT"),
            "{error}"
        );
        Ok(())
    }
}
