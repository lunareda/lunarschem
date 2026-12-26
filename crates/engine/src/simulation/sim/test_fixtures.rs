// SPDX-License-Identifier: GPL-3.0-or-later
//! A stand-in simulator and sample results shared by the engine's tests.

use super::*;
use lunarschem_sim::{SimOutput, SimRequest};

#[derive(Debug)]
pub(crate) struct MockSimBackend {
    pub(crate) raw: Vec<u8>,
}

impl lunarschem_sim::SimBackend for MockSimBackend {
    fn name(&self) -> &'static str {
        "mock-spice"
    }

    fn run(&self, _request: &SimRequest) -> Result<SimOutput, SimError> {
        Ok(SimOutput {
            raw_bytes: self.raw.clone(),
            log: "Mock ngspice ok".to_owned(),
            exit_code: 0,
            duration_ms: 2,
            simulator_version: Some("mock-47".to_owned()),
            digital_vcd: None,
        })
    }
}

pub(crate) fn sample_ascii_multiplot() -> String {
    "\
Title: * RC test
Plotname: Operating Point
Flags: real
No. Variables: 2
No. Points: 1
Variables:
\t0\tv(in)\tvoltage
\t1\ti(v1)\tcurrent
Values:
0\t1.0
\t-1.0e-3

Title: * RC test
Plotname: AC Analysis
Flags: complex
No. Variables: 2
No. Points: 3
Variables:
\t0\tfrequency\tfrequency\tgrid=3
\t1\tv(out)\tvoltage
Values:
0\t1.0e+02,0.0
\t1.0,0.0
1\t1.0e+05,0.0
\t0.5,-0.5
2\t1.0e+07,0.0
\t0.01,-0.1
"
    .to_owned()
}
