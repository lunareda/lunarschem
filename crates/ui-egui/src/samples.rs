// SPDX-License-Identifier: GPL-3.0-or-later
//! Self-contained built-in schematic and symbol samples for the Start/Home gallery,
//! headless tests, desktop, and `wasm32` web targets (zero disk I/O).

/// A self-contained schematic or symbol sample along with any external symbols it needs.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinSample {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub doc_name: &'static str,
    pub text: &'static str,
    pub symbols: &'static [(&'static str, &'static str)],
}

const SAMPLE_RES_SYM: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=resistor
format="@name @pinlist @value m=@m"
template="name=R1 value=1k m=1"}
V {}
S {}
E {}
L 4 0 20 0 30 {}
L 4 0 20 7.5 17.5 {}
L 4 -7.5 12.5 7.5 17.5 {}
L 4 -7.5 12.5 7.5 7.5 {}
L 4 -7.5 2.5 7.5 7.5 {}
L 4 -7.5 2.5 7.5 -2.5 {}
L 4 -7.5 -7.5 7.5 -2.5 {}
L 4 -7.5 -7.5 7.5 -12.5 {}
L 4 -7.5 -17.5 7.5 -12.5 {}
L 4 -7.5 -17.5 0 -20 {}
L 4 0 -30 0 -20 {}
L 4 2.5 -22.5 7.5 -22.5 {}
L 4 5 -25 5 -20 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout pinnumber=1}
B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout pinnumber=2}
T {@#0:pinnumber} -10 -26.25 0 1 0.2 0.2 {layer=13}
T {@#1:pinnumber} -10 16.25 0 1 0.2 0.2 {layer=13}
T {@name} 15 -18.75 0 0 0.2 0.2 {}
T {@value} 15 -6.25 0 0 0.2 0.2 {}
T {m=@m} 15 6.25 0 0 0.2 0.2 {}
"#;

const SAMPLE_CAPA_SYM: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=capacitor
format="@name @pinlist @value m=@m"
template="name=C1 value=10p m=1"}
V {}
S {}
E {}
L 4 0 -30 0 -5 {}
L 4 -12.5 -5 12.5 -5 {}
L 4 -12.5 5 12.5 5 {}
L 4 0 5 0 30 {}
B 5 -2.5 -32.5 2.5 -27.5 {name=P dir=inout pinnumber=1}
B 5 -2.5 27.5 2.5 32.5 {name=M dir=inout pinnumber=2}
T {@name} 15 -18.75 0 0 0.2 0.2 {}
T {@value} 15 -6.25 0 0 0.2 0.2 {}
T {m=@m} 15 6.25 0 0 0.2 0.2 {}
"#;

const SAMPLE_GND_SYM: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=label
global=ground
template="name=l1 lab=0"}
V {}
S {}
E {}
L 4 0 0 0 12.5 {}
L 4 -7.5 12.5 7.5 12.5 {}
L 4 -5 16.25 5 16.25 {}
L 4 -2.5 20 2.5 20 {}
B 5 -2.5 -2.5 2.5 2.5 {name=p dir=inout}
T {@lab} 7.5 5 0 0 0.2 0.2 {}
"#;

const SAMPLE_LAB_PIN_SYM: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
K {type=label
template="name=p1 lab=IN"}
V {}
S {}
E {}
B 5 -1.5 -1.5 1.5 1.5 {name=p dir=in}
T {@lab} -7.5 -6 0 1 0.28 0.28 {}
"#;

const RC_LOWPASS_SCH: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
V {}
S {}
E {}
T {RC Low-Pass Filter} -80 -120 0 0 0.35 0.35 {}
N -60 -40 10 -40 {lab=VIN}
N 70 -40 160 -40 {lab=VOUT}
N 120 -40 120 -10 {lab=VOUT}
N 120 50 120 80 {lab=0}
C {lab_pin.sym} -60 -40 0 0 {name=l1 lab=VIN}
C {res.sym} 40 -40 3 0 {name=R1 value=10k m=1}
C {capa.sym} 120 20 0 0 {name=C1 value=100p m=1}
C {gnd.sym} 120 80 0 0 {name=g1 lab=0}
C {lab_pin.sym} 160 -40 0 1 {name=l2 lab=VOUT}
"#;

const DIVIDER_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "Resistive Divider (.fsch)" (at -60 -110) (rot 0) (scale 0.32 0.32) (layer text))
  (wire (from -60 -60) (to 40 -60) (prop "lab" "VIN"))
  (wire (from 40 -60) (to 40 -50) (prop "lab" "VIN"))
  (wire (from 40 10) (to 40 30) (prop "lab" "VMID"))
  (wire (from 40 20) (to 130 20) (prop "lab" "VMID"))
  (wire (from 40 90) (to 40 110) (prop "lab" "0"))
  (instance "res.sym" (at 40 -20) (rot 0) (prop "name" "Rtop") (prop "value" "2k") (prop "m" "1"))
  (instance "res.sym" (at 40 60) (rot 0) (prop "name" "Rbot") (prop "value" "1k") (prop "m" "1"))
  (instance "gnd.sym" (at 40 110) (rot 0) (prop "name" "g1") (prop "lab" "0"))
  (instance "lab_pin.sym" (at -60 -60) (rot 0) (prop "name" "l1") (prop "lab" "VIN"))
  (instance "lab_pin.sym" (at 130 20) (rot 0) (flip true) (prop "name" "l2") (prop "lab" "VMID"))
)
"#;

const SAMPLES: &[BuiltinSample] = &[
    BuiltinSample {
        id: "rc_lowpass",
        title: "RC Low-Pass Filter",
        subtitle: "First-order analog filter (.sch + resolved symbols)",
        doc_name: "rc_lowpass.sch",
        text: RC_LOWPASS_SCH,
        symbols: &[
            ("res.sym", SAMPLE_RES_SYM),
            ("capa.sym", SAMPLE_CAPA_SYM),
            ("gnd.sym", SAMPLE_GND_SYM),
            ("lab_pin.sym", SAMPLE_LAB_PIN_SYM),
        ],
    },
    BuiltinSample {
        id: "divider_fsch",
        title: "Voltage Divider (Native .fsch)",
        subtitle: "Native S-expression schematic format",
        doc_name: "divider.fsch",
        text: DIVIDER_FSCH,
        symbols: &[
            ("res.sym", SAMPLE_RES_SYM),
            ("gnd.sym", SAMPLE_GND_SYM),
            ("lab_pin.sym", SAMPLE_LAB_PIN_SYM),
        ],
    },
    BuiltinSample {
        id: "res_sym",
        title: "Resistor Symbol Blueprint",
        subtitle: "Standalone .sym with pins & template props",
        doc_name: "res.sym",
        text: SAMPLE_RES_SYM,
        symbols: &[],
    },
];

/// Return the curated built-in samples shown in the Home gallery and default session.
#[must_use]
pub fn builtin_samples() -> &'static [BuiltinSample] {
    SAMPLES
}
