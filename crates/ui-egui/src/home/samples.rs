// SPDX-License-Identifier: GPL-3.0-or-later
//! Self-contained built-in schematic and symbol samples for the Start/Home gallery,
//! headless tests, desktop, and `wasm32` web targets (zero disk I/O).

/// High-level sample category for Examples filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleCategory {
    Schematic,
    Symbol,
}

impl SampleCategory {
    /// Human-readable category label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Schematic => "Schematic",
            Self::Symbol => "Symbol",
        }
    }
}

/// A self-contained schematic or symbol sample along with any optional project-local symbols.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinSample {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub doc_name: &'static str,
    pub category: SampleCategory,
    pub analysis_tag: &'static str,
    pub featured: bool,
    pub text: &'static str,
    pub symbols: &'static [(&'static str, &'static str)],
}

const RC_LOWPASS_SCH: &str = r#"v {xschem version=3.4.8 file_version=1.2}
G {}
V {}
S {}
E {}
T {RC Low-Pass Filter} -140 -165 0 0 0.35 0.35 {}
N -60 -40 10 -40 {lab=VIN}
N 70 -40 160 -40 {lab=VOUT}
N 120 -40 120 -10 {lab=VOUT}
N 120 50 120 80 {lab=0}
C {lab_pin.sym} -60 -40 0 0 {name=l1 lab=VIN}
C {res.sym} 40 -40 3 0 {name=R1 value=10k m=1}
C {capa.sym} 120 20 0 0 {name=C1 value=100p m=1}
C {gnd.sym} 120 80 0 0 {name=g1 lab=0}
C {lab_pin.sym} 160 -40 0 1 {name=l2 lab=VOUT}
C {devices/vsource.sym} -140 20 0 0 {name=V1 value="dc 0 ac 1 pulse(0 1 0 1n 1n 5u 10u)"}
C {devices/lab_pin.sym} -140 -10 0 0 {name=l3 lab=VIN}
C {devices/gnd.sym} -140 50 0 0 {name=g2 lab=0}
C {devices/code_shown.sym} -140 -110 0 0 {name=SPICE value=".ac dec 20 10 10Meg"}
"#;

const DIVIDER_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "Resistive Divider (.fsch)" (at -140 -160) (rot 0) (scale 0.32 0.32) (layer text))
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
  (instance "devices/vsource.sym" (at -140 20) (rot 0) (prop "name" "V1") (prop "value" "3.3"))
  (instance "devices/lab_pin.sym" (at -140 -10) (rot 0) (prop "name" "l3") (prop "lab" "VIN"))
  (instance "devices/gnd.sym" (at -140 50) (rot 0) (prop "name" "g2") (prop "lab" "0"))
  (instance "devices/code_shown.sym" (at -140 -110) (rot 0) (prop "name" "SPICE") (prop "value" ".op"))
)
"#;

const RLC_BANDPASS_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "Series RLC Bandpass Filter (f0 = 15.9 kHz)" (at -120 -165) (rot 0) (scale 0.32 0.32) (layer text))
  (wire (from -120 -10) (to -120 -40) (prop "lab" "VIN"))
  (wire (from -120 -40) (to -90 -40) (prop "lab" "VIN"))
  (wire (from -30 -40) (to 10 -40) (prop "lab" "VMID"))
  (wire (from 70 -40) (to 160 -40) (prop "lab" "VOUT"))
  (wire (from 120 -40) (to 120 -10) (prop "lab" "VOUT"))
  (instance "devices/vsource.sym" (at -120 20) (rot 0) (prop "name" "V1") (prop "value" "dc 0 ac 1"))
  (instance "devices/gnd.sym" (at -120 50) (rot 0) (prop "name" "g1") (prop "lab" "0"))
  (instance "devices/ind.sym" (at -60 -40) (rot 270) (prop "name" "L1") (prop "value" "1m") (prop "m" "1"))
  (instance "devices/capa.sym" (at 40 -40) (rot 270) (prop "name" "C1") (prop "value" "100n") (prop "m" "1"))
  (instance "devices/res.sym" (at 120 20) (rot 0) (prop "name" "R1") (prop "value" "100") (prop "m" "1"))
  (instance "devices/gnd.sym" (at 120 50) (rot 0) (prop "name" "g2") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at 160 -40) (rot 0) (flip true) (prop "name" "l1") (prop "lab" "VOUT"))
  (instance "devices/code_shown.sym" (at -120 -115) (rot 0) (prop "name" "SPICE") (prop "value" ".ac dec 50 100 1Meg"))
)
"#;

const OPAMP_INVERTING_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "Inverting Op-Amp Stage (Av = -10, 20 dB)" (at -80 -140) (rot 0) (scale 0.32 0.32) (layer text))
  (wire (from -80 20) (to -10 20) (prop "lab" "VIN"))
  (wire (from 50 20) (to 80 20) (prop "lab" "VSUM"))
  (wire (from 80 20) (to 80 80) (prop "lab" "VSUM"))
  (wire (from 80 80) (to 90 80) (prop "lab" "VSUM"))
  (wire (from 150 80) (to 160 80) (prop "lab" "VOUT"))
  (wire (from 160 0) (to 160 80) (prop "lab" "VOUT"))
  (wire (from 160 0) (to 200 0) (prop "lab" "VOUT"))
  (instance "devices/vsource.sym" (at -80 50) (rot 0) (prop "name" "V1") (prop "value" "dc 0 ac 1"))
  (instance "devices/gnd.sym" (at -80 80) (rot 0) (prop "name" "g1") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at -80 20) (rot 0) (prop "name" "l1") (prop "lab" "VIN"))
  (instance "devices/res.sym" (at 20 20) (rot 270) (prop "name" "Rin") (prop "value" "1k") (prop "m" "1"))
  (instance "devices/res.sym" (at 120 80) (rot 270) (prop "name" "Rf") (prop "value" "10k") (prop "m" "1"))
  (instance "devices/opamp_ideal.sym" (at 120 0) (rot 0) (prop "name" "U1") (prop "gain" "1e5"))
  (instance "devices/gnd.sym" (at 80 -20) (rot 0) (prop "name" "g2") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at 200 0) (rot 0) (flip true) (prop "name" "l2") (prop "lab" "VOUT"))
  (instance "devices/code_shown.sym" (at -80 -90) (rot 0) (prop "name" "SPICE") (prop "value" ".ac dec 20 10 1Meg"))
)
"#;

const NMOS_COMMON_SOURCE_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "NMOS Common-Source Operating Point" (at -140 -175) (rot 0) (scale 0.32 0.32) (layer text))
  (wire (from -60 -10) (to -60 0) (prop "lab" "VG"))
  (wire (from -60 0) (to 60 0) (prop "lab" "VG"))
  (wire (from 100 -50) (to 100 -30) (prop "lab" "VD"))
  (wire (from 100 -40) (to 140 -40) (prop "lab" "VD"))
  (wire (from 100 0) (to 100 30) (prop "lab" "0"))
  (instance "devices/vsource.sym" (at -140 20) (rot 0) (prop "name" "Vdd") (prop "value" "3.3"))
  (instance "devices/vdd.sym" (at -140 -10) (rot 0) (prop "name" "v1") (prop "lab" "VDD"))
  (instance "devices/gnd.sym" (at -140 50) (rot 0) (prop "name" "g1") (prop "lab" "0"))
  (instance "devices/vsource.sym" (at -60 20) (rot 0) (prop "name" "Vin") (prop "value" "1.5"))
  (instance "devices/gnd.sym" (at -60 50) (rot 0) (prop "name" "g2") (prop "lab" "0"))
  (instance "devices/res.sym" (at 100 -80) (rot 0) (prop "name" "Rd") (prop "value" "1k") (prop "m" "1"))
  (instance "devices/vdd.sym" (at 100 -110) (rot 0) (prop "name" "v2") (prop "lab" "VDD"))
  (instance "devices/nmos.sym" (at 80 0) (rot 0) (prop "name" "M1") (prop "model" "nmos_demo") (prop "w" "20u") (prop "l" "1u") (prop "m" "1"))
  (instance "devices/gnd.sym" (at 100 30) (rot 0) (prop "name" "g3") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at 140 -40) (rot 0) (flip true) (prop "name" "l1") (prop "lab" "VD"))
  (instance "devices/code_shown.sym" (at -140 -125) (rot 0) (prop "name" "SPICE") (prop "value" ".model nmos_demo nmos (level=1 vto=0.7 kp=200u)\n.op"))
)
"#;

const CMOS_INVERTER_FSCH: &str = r#"(ferroschem_sch (version 1)
  (text "CMOS Inverter (.tran)" (at -140 -175) (rot 0) (scale 0.32 0.32) (layer text))
  (wire (from 20 0) (to 60 0) (prop "lab" "VIN"))
  (wire (from 60 -40) (to 60 40) (prop "lab" "VIN"))
  (wire (from 100 -10) (to 100 10) (prop "lab" "VOUT"))
  (wire (from 100 0) (to 150 0) (prop "lab" "VOUT"))
  (wire (from 100 -70) (to 120 -70) (prop "lab" "VDD"))
  (wire (from 120 -70) (to 120 -40) (prop "lab" "VDD"))
  (wire (from 100 -40) (to 120 -40) (prop "lab" "VDD"))
  (wire (from 100 40) (to 120 40) (prop "lab" "0"))
  (wire (from 120 40) (to 120 70) (prop "lab" "0"))
  (wire (from 100 70) (to 120 70) (prop "lab" "0"))
  (instance "devices/vsource.sym" (at -140 20) (rot 0) (prop "name" "Vdd") (prop "value" "3.3"))
  (instance "devices/vdd.sym" (at -140 -10) (rot 0) (prop "name" "v1") (prop "lab" "VDD"))
  (instance "devices/gnd.sym" (at -140 50) (rot 0) (prop "name" "g1") (prop "lab" "0"))
  (instance "devices/vsource.sym" (at -60 20) (rot 0) (prop "name" "Vin") (prop "value" "pulse(0 3.3 0 1n 1n 50n 100n)") (label_offset 1 -100 50))
  (instance "devices/lab_pin.sym" (at -60 -10) (rot 0) (prop "name" "l1") (prop "lab" "VIN"))
  (instance "devices/gnd.sym" (at -60 50) (rot 0) (prop "name" "g2") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at 20 0) (rot 0) (prop "name" "l2") (prop "lab" "VIN"))
  (instance "devices/pmos.sym" (at 80 -40) (rot 0) (prop "name" "M2") (prop "model" "PMOS") (prop "w" "20u") (prop "l" "1u") (prop "m" "1"))
  (instance "devices/vdd.sym" (at 100 -70) (rot 0) (prop "name" "v2") (prop "lab" "VDD"))
  (instance "devices/nmos.sym" (at 80 40) (rot 0) (prop "name" "M1") (prop "model" "NMOS") (prop "w" "10u") (prop "l" "1u") (prop "m" "1"))
  (instance "devices/gnd.sym" (at 100 70) (rot 0) (prop "name" "g3") (prop "lab" "0"))
  (instance "devices/lab_pin.sym" (at 150 0) (rot 0) (flip true) (prop "name" "l3") (prop "lab" "VOUT"))
  (instance "devices/code_shown.sym" (at -140 -125) (rot 0) (prop "name" "SPICE") (prop "value" ".tran 1n 200n"))
)
"#;

const RES_FSYM: &str = include_str!("../../../engine/assets/fundamentals/res.fsym");

const SAMPLES: &[BuiltinSample] = &[
    BuiltinSample {
        id: "rc_lowpass",
        title: "RC Low-Pass Filter",
        subtitle: "First-order AC/Tran testbench (fc = 159 kHz)",
        doc_name: "rc_lowpass.sch",
        category: SampleCategory::Schematic,
        analysis_tag: "AC / Tran · xschem .sch",
        featured: true,
        text: RC_LOWPASS_SCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "divider_fsch",
        title: "Voltage Divider (.op)",
        subtitle: "3.3 V resistive divider (Native .fsch)",
        doc_name: "divider.fsch",
        category: SampleCategory::Schematic,
        analysis_tag: "DC .op · Native .fsch",
        featured: true,
        text: DIVIDER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "rlc_bandpass",
        title: "RLC Bandpass Filter",
        subtitle: "Series L-C-R resonator (f0 = 15.9 kHz)",
        doc_name: "rlc_bandpass.fsch",
        category: SampleCategory::Schematic,
        analysis_tag: "AC Sweep · Native .fsch",
        featured: false,
        text: RLC_BANDPASS_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "opamp_inverting",
        title: "Inverting Op-Amp Stage",
        subtitle: "Ideal op-amp gain stage (Av = -10 / 20 dB)",
        doc_name: "opamp_inverting.fsch",
        category: SampleCategory::Schematic,
        analysis_tag: "AC Gain · Native .fsch",
        featured: true,
        text: OPAMP_INVERTING_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "nmos_common_source",
        title: "NMOS Common-Source Amp",
        subtitle: "Level-1 MOSFET DC operating point (.op)",
        doc_name: "nmos_common_source.fsch",
        category: SampleCategory::Schematic,
        analysis_tag: "DC .op · Native .fsch",
        featured: false,
        text: NMOS_COMMON_SOURCE_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "cmos_inverter",
        title: "CMOS Inverter",
        subtitle: "Built-in NMOS + PMOS logic inverter (.tran)",
        doc_name: "cmos_inverter.fsch",
        category: SampleCategory::Schematic,
        analysis_tag: "Tran · Native .fsch",
        featured: true,
        text: CMOS_INVERTER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "res_sym",
        title: "Resistor Symbol Blueprint",
        subtitle: "Standalone native .fsym with pins & template props",
        doc_name: "res.fsym",
        category: SampleCategory::Symbol,
        analysis_tag: "Symbol · Native .fsym",
        featured: true,
        text: RES_FSYM,
        symbols: &[],
    },
];

/// Return the curated built-in samples shown in the Home gallery and default session.
#[must_use]
pub fn builtin_samples() -> &'static [BuiltinSample] {
    SAMPLES
}
