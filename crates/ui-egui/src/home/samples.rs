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

/// Complexity tier shown on example cards and filter pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleLevel {
    Basic,
    Intermediate,
    Advanced,
}

impl SampleLevel {
    /// All complexity tiers in display order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        [Self::Basic, Self::Intermediate, Self::Advanced]
    }

    /// Human-readable tier label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Intermediate => "Intermediate",
            Self::Advanced => "Advanced",
        }
    }
}

/// Circuit discipline / domain shown on example cards and filter pills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleDomain {
    Analog,
    Ic,
    Digital,
    MixedSignal,
    Symbol,
}

impl SampleDomain {
    /// All domains in display order.
    #[must_use]
    pub const fn all() -> [Self; 5] {
        [
            Self::Analog,
            Self::Ic,
            Self::Digital,
            Self::MixedSignal,
            Self::Symbol,
        ]
    }

    /// Human-readable domain label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Analog => "Analog",
            Self::Ic => "IC",
            Self::Digital => "Digital",
            Self::MixedSignal => "Mixed-Signal",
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
    pub level: SampleLevel,
    pub domain: SampleDomain,
    pub analysis_tag: &'static str,
    pub requires_pdk: Option<&'static str>,
    pub featured: bool,
    pub text: &'static str,
    pub symbols: &'static [(&'static str, &'static str)],
}

const RC_LOWPASS_SCH: &str = include_str!("../../assets/examples/rc_lowpass.sch");
const DIVIDER_FSCH: &str = include_str!("../../assets/examples/divider.fsch");
const DIODE_RECTIFIER_FSCH: &str = include_str!("../../assets/examples/diode_rectifier.fsch");
const OPAMP_INVERTING_FSCH: &str = include_str!("../../assets/examples/opamp_inverting.fsch");
const CMOS_INVERTER_FSCH: &str = include_str!("../../assets/examples/cmos_inverter.fsch");
const RLC_BANDPASS_FSCH: &str = include_str!("../../assets/examples/rlc_bandpass.fsch");
const NMOS_COMMON_SOURCE_FSCH: &str = include_str!("../../assets/examples/nmos_common_source.fsch");
const BJT_COMMON_EMITTER_FSCH: &str = include_str!("../../assets/examples/bjt_common_emitter.fsch");
const SALLEN_KEY_LPF_FSCH: &str = include_str!("../../assets/examples/sallen_key_lpf.fsch");
const LDO_REGULATOR_FSCH: &str = include_str!("../../assets/examples/ldo_regulator.fsch");
const CMOS_DIFF_PAIR_FSCH: &str = include_str!("../../assets/examples/cmos_diff_pair.fsch");
const XSPICE_RIPPLE_COUNTER_FSCH: &str =
    include_str!("../../assets/examples/xspice_ripple_counter.fsch");
const MIXED_PWM_DEMOD_FSCH: &str = include_str!("../../assets/examples/mixed_pwm_demod.fsch");
const TIMER_555_ASTABLE_FSCH: &str = include_str!("../../assets/examples/timer_555_astable.fsch");
const BUCK_CONVERTER_FSCH: &str = include_str!("../../assets/examples/buck_converter.fsch");
const SKY130_INVERTER_FSCH: &str = include_str!("../../assets/examples/sky130_inverter.fsch");
const RES_FSYM: &str = include_str!("../../../engine/assets/fundamentals/res.fsym");

const SAMPLES: &[BuiltinSample] = &[
    // --- Basic ---
    BuiltinSample {
        id: "rc_lowpass",
        title: "RC Low-Pass Filter",
        subtitle: "First-order AC/Tran testbench (fc = 159 kHz)",
        doc_name: "rc_lowpass.sch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "AC / Tran · xschem .sch",
        requires_pdk: None,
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
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "DC .op · Native .fsch",
        requires_pdk: None,
        featured: true,
        text: DIVIDER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "diode_rectifier",
        title: "Half-Wave Diode Rectifier",
        subtitle: "1N4007-class starter rectifier with RC reservoir",
        doc_name: "diode_rectifier.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Starter Model",
        requires_pdk: None,
        featured: false,
        text: DIODE_RECTIFIER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "opamp_inverting",
        title: "Inverting Op-Amp Stage",
        subtitle: "Ideal op-amp gain stage (Av = -10 / 20 dB)",
        doc_name: "opamp_inverting.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Gain · Native .fsch",
        requires_pdk: None,
        featured: true,
        text: OPAMP_INVERTING_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "cmos_inverter",
        title: "CMOS Inverter",
        subtitle: "Built-in NMOS + PMOS logic inverter (.tran)",
        doc_name: "cmos_inverter.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Ic,
        analysis_tag: "Tran · Native .fsch",
        requires_pdk: None,
        featured: true,
        text: CMOS_INVERTER_FSCH,
        symbols: &[],
    },
    // --- Intermediate ---
    BuiltinSample {
        id: "rlc_bandpass",
        title: "RLC Bandpass Filter",
        subtitle: "Series L-C-R resonator (f0 = 15.9 kHz)",
        doc_name: "rlc_bandpass.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Native .fsch",
        requires_pdk: None,
        featured: false,
        text: RLC_BANDPASS_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "nmos_common_source",
        title: "NMOS Common-Source Amp",
        subtitle: "Level-1 MOSFET DC operating point (.op)",
        doc_name: "nmos_common_source.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Ic,
        analysis_tag: "DC .op · Native .fsch",
        requires_pdk: None,
        featured: false,
        text: NMOS_COMMON_SOURCE_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "bjt_common_emitter",
        title: "BJT Common-Emitter Amplifier",
        subtitle: "2N2222-class AC-coupled voltage-divider gain stage",
        doc_name: "bjt_common_emitter.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Starter Model",
        requires_pdk: None,
        featured: false,
        text: BJT_COMMON_EMITTER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "sallen_key_lpf",
        title: "Sallen-Key 2nd-Order LPF",
        subtitle: "LM358-class active Butterworth low-pass (fc = 10.7 kHz)",
        doc_name: "sallen_key_lpf.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Starter Op-Amp",
        requires_pdk: None,
        featured: true,
        text: SALLEN_KEY_LPF_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "ldo_regulator",
        title: "3.3 V Linear Regulator",
        subtitle: "5 V to 3.3 V starter LDO with output capacitor & load",
        doc_name: "ldo_regulator.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Starter LDO",
        requires_pdk: None,
        featured: false,
        text: LDO_REGULATOR_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "cmos_diff_pair",
        title: "CMOS Differential Pair",
        subtitle: "NMOS differential pair with 200 uA tail current source",
        doc_name: "cmos_diff_pair.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Ic,
        analysis_tag: "AC Diff Gain · Native .fsch",
        requires_pdk: None,
        featured: false,
        text: CMOS_DIFF_PAIR_FSCH,
        symbols: &[],
    },
    // --- Advanced ---
    BuiltinSample {
        id: "xspice_ripple_counter",
        title: "XSPICE 2-Bit Ripple Counter",
        subtitle: "Event-driven d_dff toggle stages + A/D & D/A bridges",
        doc_name: "xspice_ripple_counter.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Digital,
        analysis_tag: "XSPICE Digital · Native .fsch",
        requires_pdk: None,
        featured: true,
        text: XSPICE_RIPPLE_COUNTER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "mixed_pwm_demod",
        title: "Mixed-Signal PWM Demodulator",
        subtitle: "PWM through an ADC bridge, inverter, DAC bridge and RC low-pass",
        doc_name: "mixed_pwm_demod.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::MixedSignal,
        analysis_tag: "XSPICE Mixed · Native .fsch",
        requires_pdk: None,
        featured: false,
        text: MIXED_PWM_DEMOD_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "timer_555_astable",
        title: "555 Astable Oscillator",
        subtitle: "Behavioral 555 timer RC relaxation oscillator (4.8 kHz)",
        doc_name: "timer_555_astable.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::MixedSignal,
        analysis_tag: "Tran · Starter 555",
        requires_pdk: None,
        featured: true,
        text: TIMER_555_ASTABLE_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "buck_converter",
        title: "Buck DC-DC Converter",
        subtitle: "12 V to 5 V, 50 kHz switching step-down with 1N5819",
        doc_name: "buck_converter.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Power Switching",
        requires_pdk: None,
        featured: false,
        text: BUCK_CONVERTER_FSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "sky130_inverter",
        title: "SKY130 1.8 V CMOS Inverter",
        subtitle: "Open-source SkyWater 130 nm MOSFET inverter (tt corner)",
        doc_name: "sky130_inverter.fsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Ic,
        analysis_tag: "SKY130A Pack · .tran",
        requires_pdk: Some("sky130-core"),
        featured: false,
        text: SKY130_INVERTER_FSCH,
        symbols: &[],
    },
    // --- Symbol Blueprint ---
    BuiltinSample {
        id: "res_sym",
        title: "Resistor Symbol Blueprint",
        subtitle: "Standalone native .fsym with pins & template props",
        doc_name: "res.fsym",
        category: SampleCategory::Symbol,
        level: SampleLevel::Basic,
        domain: SampleDomain::Symbol,
        analysis_tag: "Symbol · Native .fsym",
        requires_pdk: None,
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
