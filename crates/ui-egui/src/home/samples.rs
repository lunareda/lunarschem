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
const DIVIDER_LSCH: &str = include_str!("../../assets/examples/divider.lsch");
const DIODE_RECTIFIER_LSCH: &str = include_str!("../../assets/examples/diode_rectifier.lsch");
const OPAMP_INVERTING_LSCH: &str = include_str!("../../assets/examples/opamp_inverting.lsch");
const CMOS_INVERTER_LSCH: &str = include_str!("../../assets/examples/cmos_inverter.lsch");
const RLC_BANDPASS_LSCH: &str = include_str!("../../assets/examples/rlc_bandpass.lsch");
const NMOS_COMMON_SOURCE_LSCH: &str = include_str!("../../assets/examples/nmos_common_source.lsch");
const BJT_COMMON_EMITTER_LSCH: &str = include_str!("../../assets/examples/bjt_common_emitter.lsch");
const SALLEN_KEY_LPF_LSCH: &str = include_str!("../../assets/examples/sallen_key_lpf.lsch");
const LDO_REGULATOR_LSCH: &str = include_str!("../../assets/examples/ldo_regulator.lsch");
const CMOS_DIFF_PAIR_LSCH: &str = include_str!("../../assets/examples/cmos_diff_pair.lsch");
const XSPICE_RIPPLE_COUNTER_LSCH: &str =
    include_str!("../../assets/examples/xspice_ripple_counter.lsch");
const MIXED_PWM_DEMOD_LSCH: &str = include_str!("../../assets/examples/mixed_pwm_demod.lsch");
const TIMER_555_ASTABLE_LSCH: &str = include_str!("../../assets/examples/timer_555_astable.lsch");
const BUCK_CONVERTER_LSCH: &str = include_str!("../../assets/examples/buck_converter.lsch");
const SKY130_INVERTER_LSCH: &str = include_str!("../../assets/examples/sky130_inverter.lsch");
const RES_LSYM: &str = include_str!("../../../engine/assets/fundamentals/res.lsym");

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
        id: "divider_lsch",
        title: "Voltage Divider (.op)",
        subtitle: "3.3 V resistive divider (Native .lsch)",
        doc_name: "divider.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "DC .op · Native .lsch",
        requires_pdk: None,
        featured: true,
        text: DIVIDER_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "diode_rectifier",
        title: "Half-Wave Diode Rectifier",
        subtitle: "1N4007-class starter rectifier with RC reservoir",
        doc_name: "diode_rectifier.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Starter Model",
        requires_pdk: None,
        featured: false,
        text: DIODE_RECTIFIER_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "opamp_inverting",
        title: "Inverting Op-Amp Stage",
        subtitle: "Ideal op-amp gain stage (Av = -10 / 20 dB)",
        doc_name: "opamp_inverting.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Gain · Native .lsch",
        requires_pdk: None,
        featured: true,
        text: OPAMP_INVERTING_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "cmos_inverter",
        title: "CMOS Inverter",
        subtitle: "Built-in NMOS + PMOS logic inverter (.tran)",
        doc_name: "cmos_inverter.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Basic,
        domain: SampleDomain::Ic,
        analysis_tag: "Tran · Native .lsch",
        requires_pdk: None,
        featured: true,
        text: CMOS_INVERTER_LSCH,
        symbols: &[],
    },
    // --- Intermediate ---
    BuiltinSample {
        id: "rlc_bandpass",
        title: "RLC Bandpass Filter",
        subtitle: "Series L-C-R resonator (f0 = 15.9 kHz)",
        doc_name: "rlc_bandpass.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Native .lsch",
        requires_pdk: None,
        featured: false,
        text: RLC_BANDPASS_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "nmos_common_source",
        title: "NMOS Common-Source Amp",
        subtitle: "Level-1 MOSFET DC operating point (.op)",
        doc_name: "nmos_common_source.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Ic,
        analysis_tag: "DC .op · Native .lsch",
        requires_pdk: None,
        featured: false,
        text: NMOS_COMMON_SOURCE_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "bjt_common_emitter",
        title: "BJT Common-Emitter Amplifier",
        subtitle: "2N2222-class AC-coupled voltage-divider gain stage",
        doc_name: "bjt_common_emitter.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Starter Model",
        requires_pdk: None,
        featured: false,
        text: BJT_COMMON_EMITTER_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "sallen_key_lpf",
        title: "Sallen-Key 2nd-Order LPF",
        subtitle: "LM358-class active Butterworth low-pass (fc = 10.7 kHz)",
        doc_name: "sallen_key_lpf.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "AC Sweep · Starter Op-Amp",
        requires_pdk: None,
        featured: true,
        text: SALLEN_KEY_LPF_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "ldo_regulator",
        title: "3.3 V Linear Regulator",
        subtitle: "5 V to 3.3 V starter LDO with output capacitor & load",
        doc_name: "ldo_regulator.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Starter LDO",
        requires_pdk: None,
        featured: false,
        text: LDO_REGULATOR_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "cmos_diff_pair",
        title: "CMOS Differential Pair",
        subtitle: "NMOS differential pair with 200 uA tail current source",
        doc_name: "cmos_diff_pair.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Intermediate,
        domain: SampleDomain::Ic,
        analysis_tag: "AC Diff Gain · Native .lsch",
        requires_pdk: None,
        featured: false,
        text: CMOS_DIFF_PAIR_LSCH,
        symbols: &[],
    },
    // --- Advanced ---
    BuiltinSample {
        id: "xspice_ripple_counter",
        title: "XSPICE 2-Bit Ripple Counter",
        subtitle: "Event-driven d_dff toggle stages + A/D & D/A bridges",
        doc_name: "xspice_ripple_counter.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Digital,
        analysis_tag: "XSPICE Digital · Native .lsch",
        requires_pdk: None,
        featured: true,
        text: XSPICE_RIPPLE_COUNTER_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "mixed_pwm_demod",
        title: "Mixed-Signal PWM Demodulator",
        subtitle: "PWM through an ADC bridge, inverter, DAC bridge and RC low-pass",
        doc_name: "mixed_pwm_demod.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::MixedSignal,
        analysis_tag: "XSPICE Mixed · Native .lsch",
        requires_pdk: None,
        featured: false,
        text: MIXED_PWM_DEMOD_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "timer_555_astable",
        title: "555 Astable Oscillator",
        subtitle: "Behavioral 555 timer RC relaxation oscillator (4.8 kHz)",
        doc_name: "timer_555_astable.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::MixedSignal,
        analysis_tag: "Tran · Starter 555",
        requires_pdk: None,
        featured: true,
        text: TIMER_555_ASTABLE_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "buck_converter",
        title: "Buck DC-DC Converter",
        subtitle: "12 V to 5 V, 50 kHz switching step-down with 1N5819",
        doc_name: "buck_converter.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Analog,
        analysis_tag: "Tran · Power Switching",
        requires_pdk: None,
        featured: false,
        text: BUCK_CONVERTER_LSCH,
        symbols: &[],
    },
    BuiltinSample {
        id: "sky130_inverter",
        title: "SKY130 1.8 V CMOS Inverter",
        subtitle: "Open-source SkyWater 130 nm MOSFET inverter (tt corner)",
        doc_name: "sky130_inverter.lsch",
        category: SampleCategory::Schematic,
        level: SampleLevel::Advanced,
        domain: SampleDomain::Ic,
        analysis_tag: "SKY130A Pack · .tran",
        requires_pdk: Some("sky130-core"),
        featured: false,
        text: SKY130_INVERTER_LSCH,
        symbols: &[],
    },
    // --- Symbol Blueprint ---
    BuiltinSample {
        id: "res_sym",
        title: "Resistor Symbol Blueprint",
        subtitle: "Standalone native .lsym with pins & template props",
        doc_name: "res.lsym",
        category: SampleCategory::Symbol,
        level: SampleLevel::Basic,
        domain: SampleDomain::Symbol,
        analysis_tag: "Symbol · Native .lsym",
        requires_pdk: None,
        featured: true,
        text: RES_LSYM,
        symbols: &[],
    },
];

/// Return the curated built-in samples shown in the Home gallery and default session.
#[must_use]
pub fn builtin_samples() -> &'static [BuiltinSample] {
    SAMPLES
}
