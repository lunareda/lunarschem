# SPICE Simulation Analyses and Waveforms

> **Where this code lives now:** the waveform crates moved to their own repository, `ferro-eda/ferrowave`, and FerroSchem uses them as a git dependency pinned to a release tag ([chapter 77](../02-rust-for-ferroschem/77-ferrowave-as-a-pinned-git-dependency.md)). File paths below are as they were when this chapter was written. In FerroWave, `crates/waveform` is `crates/ferrowave` and the viewer widget is `crates/ferrowave-egui`, each with its files grouped into folders.

In Milestone M8 we go from drawing and netlisting circuits to **simulating** them with `ngspice` and inspecting the resulting waveforms. Before writing any SPICE parser or UI widget, it helps to understand what each SPICE analysis produces and why waveforms behave differently from static spreadsheets.

---

## 1. The Four Classic SPICE Analyses

| Directive | Name | Independent Axis (`X`) | Sample Type (`Y`) | What it answers |
|---|---|---|---|---|
| `.op` | DC Operating Point | Single point | Real (`f64`) | "What are all the resting DC node voltages and branch currents?" |
| `.dc` | DC Sweep | Swept voltage/current (`V` or `I`) | Real (`f64`) | "How does `V(out)` change as `Vin` sweeps from `0 V` to `3.3 V`?" |
| `.ac` | Small-Signal AC | Frequency (`Hz`, usually log scale) | **Complex** (`re + j·im`) | "What is the filter's gain (`dB`), phase (`deg`), and `-3 dB` bandwidth?" |
| `.tran` | Transient | Time (`s`, **non-uniform steps**) | Real (`f64`) | "How does the circuit respond over time to pulses, steps, or oscillators?" |

---

## 2. Why AC Waveforms Are Complex (Bode Plots)

When you inject a small sine wave of frequency $f$ into a linear circuit containing capacitors or inductors, the output is a sine wave at the same frequency $f$, scaled in amplitude and shifted in phase. SPICE represents that as a single complex phasor `Complex64 { re, im }` at each frequency:

- **Magnitude in decibels (dB):**
  $$|H|_{\text{dB}} = 20 \log_{10}\!\left(\sqrt{\text{re}^2 + \text{im}^2}\right)$$
  (In `crates/waveform/src/model.rs`, magnitudes at or below `1e-10` clamp cleanly to `-200 dB` so exact zeros never produce `-inf` or `NaN`.)
- **Phase in degrees:**
  $$\angle H = \operatorname{atan2}(\text{im}, \text{re}) \cdot \frac{180}{\pi}$$
- **`-3 dB` Cutoff Frequency ($f_{-3\text{dB}}$):** Where magnitude drops 3 dB below the passband gain (about $0.707\times$ amplitude, or half power). Because AC sweeps use logarithmically spaced points (`dec` / `oct`), `analyze_bode` interpolates $f_{-3\text{dB}}$ in $\log_{10}(f)$ space.

---

## 3. Why Transient Waveforms Have Non-Uniform Timesteps

Unlike audio samples (fixed 48 kHz), SPICE transient solvers use **adaptive timesteps**:
- When signals change slowly, `ngspice` takes huge steps (e.g. `10 µs`) to run fast.
- During a sharp switching edge, `ngspice` shrinks the step (e.g. `1 ps`) to preserve accuracy.

If you computed the average or RMS by simply summing `y[i] / N`, dense points around a sharp edge would falsely dominate the average! Instead, `crates/waveform/src/measure.rs` integrates with the **trapezoidal rule** weighted by `dx = x[i] - x[i - 1]`:

$$\text{mean} = \frac{\sum \frac{y_{i-1} + y_i}{2}\,\Delta x_i}{\sum \Delta x_i}, \qquad \text{RMS} = \sqrt{\frac{\sum \frac{y_{i-1}^2 + y_i^2}{2}\,\Delta x_i}{\sum \Delta x_i}}$$

---

## 4. One Format-Agnostic Dataset for Analog + Future Digital (`FerroWave`)

`crates/waveform` is designed as an independent library (`ferro-eda/ferrowave`-ready) where one `WaveformDataset` holds one or more `Plot`s, and each `Signal` carries `SignalData`:
- `SignalData::Real(Vec<f64>)` for `.op`, `.dc`, `.tran`,
- `SignalData::Complex(Vec<Complex64>)` for `.ac`,
- `SignalData::Digital(Vec<DigitalLevel>)` (`Low`, `High`, `Unknown`, `HighZ`) so future VCD/FST digital logic waveforms fit into the exact same model and viewer.
