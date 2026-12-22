// SPDX-License-Identifier: GPL-3.0-or-later
//! A layout check in three steps, so that an app can run the slow middle step away from the session.
//!
//! `Session::execute("verify.drc.magic", ..)` waits for the tool, which can take minutes. An app
//! window must not stop drawing for that long, so the work is split:
//! 1. [`Session::verify_prepare`] reads the parameters, finds the PDK, reads the layout and builds
//!    the schematic's netlist. It needs the session and takes little time.
//! 2. [`VerifyRun::run`] starts the tool and reads its report. It needs nothing of the session, so
//!    it can run on another thread.
//! 3. [`Session::verify_finish`] keeps the results in the session (markers, the log, the layout's
//!    netlist) and gives the same JSON that `execute` gives.
//!
//! `execute` does the three steps one after the other, so every caller sees the same result.

use std::sync::Arc;

use ferroschem_verify::{
    DrcOptions, DrcReport, LvsOptions, LvsReport, PexOptions, PexReport, SchematicNetlist,
    ToolHost, VerifyError, run_klayout_drc, run_klayout_lvs, run_lvs, run_magic_drc, run_pex,
};
use serde_json::Value;

use crate::layout::{LayoutData, LoadedLayout};
use crate::lvs::SchematicSide;
use crate::verify::Job;
use crate::{EngineError, Session};

/// The commands that can be run in steps.
pub const STEPPED_CHECKS: [&str; 4] = [
    "verify.drc.klayout",
    "verify.drc.magic",
    "verify.lvs.run",
    "verify.pex.extract",
];

/// What the tool needs, besides the job.
pub(crate) enum CheckKind {
    Drc {
        klayout: bool,
        options: DrcOptions,
        listed: u32,
    },
    Lvs {
        klayout: bool,
        schematic: SchematicSide,
        from_document: bool,
        options: LvsOptions,
        listed: u32,
    },
    Pex {
        resistance: bool,
    },
}

/// A check that is ready to run. It owns everything it needs and can move to another thread.
pub struct VerifyRun {
    pub(crate) command: &'static str,
    pub(crate) job: Job,
    pub(crate) kind: CheckKind,
}

/// What the tool found, waiting for [`Session::verify_finish`].
pub struct VerifyDone {
    pub(crate) command: &'static str,
    pub(crate) checked: Checked,
    pub(crate) outcome: Outcome,
}

/// Which opened layout a check was about. Another one may be loaded by the time it ends.
pub(crate) enum LayoutOrigin {
    File(String),
    Data(LayoutData),
}

impl LayoutOrigin {
    pub(crate) fn is(&self, loaded: &LoadedLayout) -> bool {
        match self {
            Self::File(path) => loaded.path.as_deref() == Some(path),
            Self::Data(data) => loaded.data.as_ref().is_some_and(|d| d.is(data)),
        }
    }
}

/// What was checked, for the result.
pub(crate) struct Checked {
    pub pdk: String,
    /// The layout's file, or its name when it has none.
    pub layout: String,
    pub origin: LayoutOrigin,
}

impl Checked {
    pub(crate) fn of(job: &Job) -> Self {
        Self {
            pdk: job.pdk.name.clone(),
            layout: job.source.path.clone(),
            origin: LayoutOrigin::File(job.source.path.clone()),
        }
    }
}

pub(crate) enum Outcome {
    Drc {
        report: Result<DrcReport, VerifyError>,
        listed: u32,
    },
    Lvs {
        report: Result<LvsReport, VerifyError>,
        schematic: SchematicSide,
        from_document: bool,
        listed: u32,
    },
    Pex {
        report: Result<PexReport, VerifyError>,
    },
}

impl std::fmt::Debug for VerifyRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifyRun")
            .field("command", &self.command)
            .field("cell", &self.job.cell)
            .field("layout", &self.job.source.path)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for VerifyDone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifyDone")
            .field("command", &self.command)
            .field("layout", &self.checked.layout)
            .finish_non_exhaustive()
    }
}

impl VerifyRun {
    /// The command this run answers, such as `verify.lvs.run`.
    #[must_use]
    pub const fn command(&self) -> &'static str {
        self.command
    }

    /// The cell being checked.
    #[must_use]
    pub fn cell(&self) -> &str {
        &self.job.cell
    }

    /// The layout file being checked.
    #[must_use]
    pub fn layout_path(&self) -> &str {
        &self.job.source.path
    }

    /// Run the tools through `host` instead, for example one that the app can stop.
    pub fn set_tool_host(&mut self, host: Arc<dyn ToolHost>) {
        self.job.host = host;
    }

    /// Start the tool and read its report. This is the slow step; it touches no session.
    #[must_use]
    pub fn run(self) -> VerifyDone {
        let Self { command, job, kind } = self;
        let host = job.host.as_ref();
        let outcome = match kind {
            CheckKind::Drc {
                klayout,
                options,
                listed,
            } => {
                let run = if klayout {
                    run_klayout_drc
                } else {
                    run_magic_drc
                };
                Outcome::Drc {
                    report: run(host, &job.source, &job.pdk, &job.cell, &options),
                    listed,
                }
            }
            CheckKind::Lvs {
                klayout,
                schematic,
                from_document,
                options,
                listed,
            } => {
                let run = if klayout { run_klayout_lvs } else { run_lvs };
                let report = run(
                    host,
                    &job.source,
                    &job.pdk,
                    &job.cell,
                    SchematicNetlist {
                        spice: &schematic.spice,
                        cell: &schematic.cell,
                    },
                    &options,
                );
                Outcome::Lvs {
                    report,
                    schematic,
                    from_document,
                    listed,
                }
            }
            CheckKind::Pex { resistance } => Outcome::Pex {
                report: run_pex(
                    host,
                    &job.source,
                    &job.pdk,
                    &job.cell,
                    PexOptions {
                        timeout_ms: job.timeout_ms,
                        resistance,
                    },
                ),
            },
        };
        VerifyDone {
            command,
            checked: Checked::of(&job),
            outcome,
        }
    }
}

impl VerifyDone {
    /// The command this result answers.
    #[must_use]
    pub const fn command(&self) -> &'static str {
        self.command
    }
}

impl Session {
    /// Step 1: read the parameters of one of [`STEPPED_CHECKS`] and get everything ready.
    ///
    /// # Errors
    /// The same as `execute` gives before the tool starts: wrong parameters, no PDK, no tool host,
    /// a layout that cannot be read.
    pub fn verify_prepare(&mut self, id: &str, params: &Value) -> Result<VerifyRun, EngineError> {
        match id {
            "verify.drc.klayout" => self.prepare_drc(params, true),
            "verify.drc.magic" => self.prepare_drc(params, false),
            "verify.lvs.run" => self.prepare_lvs(params),
            "verify.pex.extract" => self.prepare_pex(params),
            other => Err(EngineError::UnknownCommand(other.to_owned())),
        }
    }

    /// Step 3: keep the results in the session and give the command's JSON result.
    ///
    /// # Errors
    /// When the tool was missing, could not start or ran out of time.
    pub fn verify_finish(&mut self, done: VerifyDone) -> Result<Value, EngineError> {
        let VerifyDone {
            checked, outcome, ..
        } = done;
        match outcome {
            Outcome::Drc { report, listed } => self.finish_drc(&checked, report?, listed),
            Outcome::Lvs {
                report,
                schematic,
                from_document,
                listed,
            } => self.finish_lvs(&checked, report?, &schematic, from_document, listed),
            Outcome::Pex { report } => self.finish_pex(&checked, &report?),
        }
    }

    /// All three steps, one after the other.
    pub(crate) fn verify_in_steps(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<Value, EngineError> {
        let run = self.verify_prepare(id, params)?;
        self.verify_finish(run.run())
    }
}
