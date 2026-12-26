// SPDX-License-Identifier: GPL-3.0-or-later
//! Results that arrive while a run is still going: a host starts a live plot, appends rows as
//! the simulator delivers them, and ends it when the run finishes. The waveform viewer keeps its
//! zoom while rows arrive.

use ferrosignal::{Plot, WaveformDataset, append_samples};

use crate::{EngineError, Session};

impl Session {
    /// Replace the results with `plot`, which further rows will extend.
    pub fn begin_live_results(&mut self, plot: Plot) -> Result<(), EngineError> {
        let mut dataset = WaveformDataset::default();
        dataset.push_plot(plot)?;
        self.sim_dataset = Some(std::sync::Arc::new(dataset));
        self.mark_sim_fresh();
        self.sim_live = true;
        self.bump_revision();
        Ok(())
    }

    /// Append rows to the live plot, one value per signal in the plot's order. Returns the plot's
    /// new point count.
    pub fn append_live_results(&mut self, rows: &[Vec<f64>]) -> Result<usize, EngineError> {
        let plot = self
            .sim_dataset
            .as_mut()
            .filter(|_| self.sim_live)
            .and_then(|d| std::sync::Arc::make_mut(d).plots.first_mut())
            .ok_or_else(|| EngineError::InvalidParams("no live results to append to".into()))?;
        let count = append_samples(plot, rows)?;
        self.bump_revision();
        Ok(count)
    }

    /// The live run has finished; the results stay as they are.
    pub const fn end_live_results(&mut self) {
        self.sim_live = false;
    }

    /// True while live results are still arriving.
    #[must_use]
    pub const fn sim_live(&self) -> bool {
        self.sim_live
    }
}
