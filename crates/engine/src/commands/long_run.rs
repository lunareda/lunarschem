// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands that start a program which can take minutes, in steps, so that an app window need not stand
//! still for them.
//!
//! [`Session::prepare_long`] reads the parameters and the documents, [`LongRun::run`] does the slow part and
//! needs nothing of the session, so it can run on another thread, and [`LongDone::finish`] keeps the results
//! in the session and gives the command's answer. `execute` does the three one after the other.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde_json::Value;

use crate::{EngineError, Session, check_run::STEPPED_CHECKS};

/// The slow part of a command. It owns everything that it needs.
pub struct LongRun {
    work: Box<dyn FnOnce(&AtomicBool) -> LongDone + Send>,
    stop: Arc<AtomicBool>,
}

/// What came of a [`LongRun`], for the session that prepared it.
pub struct LongDone(Finish);

type Finish = Box<dyn FnOnce(&mut Session) -> Result<Value, EngineError> + Send>;

impl std::fmt::Debug for LongRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LongRun")
    }
}

impl std::fmt::Debug for LongDone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LongDone")
    }
}

impl LongRun {
    /// `work` ends its programs once its flag is set.
    pub(crate) fn new<T: Send + 'static>(
        work: impl FnOnce(&AtomicBool) -> Result<T, EngineError> + Send + 'static,
        finish: impl FnOnce(&mut Session, T) -> Result<Value, EngineError> + Send + 'static,
    ) -> Self {
        Self {
            work: Box::new(move |stop| {
                let made = work(stop);
                LongDone(Box::new(move |session| finish(session, made?)))
            }),
            stop: Arc::default(),
        }
    }

    /// The flag that ends the run when set. The layout programs of a `verify` command do not look at it:
    /// they end by themselves or at their time limit.
    #[must_use]
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// Start the programs and read what they made.
    #[must_use]
    pub fn run(self) -> LongDone {
        (self.work)(&self.stop)
    }
}

impl LongDone {
    /// Keep the results in `session` and give the command's answer.
    ///
    /// # Errors
    /// A program could not be started, was stopped, or what it made cannot be read.
    pub fn finish(self, session: &mut Session) -> Result<Value, EngineError> {
        (self.0)(session)
    }
}

impl Session {
    /// Get the command `id` ready to run aside, when it is one that can take minutes.
    ///
    /// # Errors
    /// What `execute` gives before a program starts, such as wrong parameters.
    pub fn prepare_long(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Option<Result<LongRun, EngineError>> {
        Some(match id {
            "sim.run" => self.prepare_sim_run(params),
            "sim.corners.run" => self.prepare_sim_corners_run(params),
            "hdl.lint" => self.prepare_hdl_lint(params),
            "hdl.sim.run" => self.prepare_hdl_sim_run(params),
            "hdl.test.run" => self.prepare_hdl_test_run(params),
            "hdl.layout.run" => self.prepare_hdl_layout_run(params),
            "verify.pex.simulate" => self.prepare_pex_simulate(params),
            id if STEPPED_CHECKS.contains(&id) => self.verify_prepare(id, params).map(|run| {
                LongRun::new(
                    move |_| Ok(run.run()),
                    |session, done| session.verify_finish(done),
                )
            }),
            _ => return None,
        })
    }

    /// The three steps of a command of [`Self::prepare_long`], one after the other.
    pub(crate) fn run_long(&mut self, id: &str, params: &Value) -> Result<Value, EngineError> {
        match self.prepare_long(id, params) {
            Some(ready) => ready?.run().finish(self),
            None => Err(EngineError::UnknownCommand(id.to_owned())),
        }
    }
}
