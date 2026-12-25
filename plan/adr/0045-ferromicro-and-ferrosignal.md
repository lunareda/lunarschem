# ADR 0045: FerroEDA is FerroMicro, and FerroWave is FerroSignal

Status: Accepted (owner, 2026-12-25). Replaces the organisation name in [ADR 0003](./0003-rename-to-ferroschem.md) and the name
FerroWave in [ADR 0023](./0023-ferrowave-repository-widget-and-readers.md).

## Context
Before the first public release, a search found both names in use. Another project already published under the name FerroEDA on
GitHub, and RFID labels, a speaker and a Wi-Fi scanner for Windows are called FerroWave.

## Decision
1. The organisation and umbrella brand is **FerroMicro** (`github.com/ferromicro`, domain `ferromicro.org`).
2. The waveform viewer is **FerroSignal**: repository, crates, program and names on screen. FerroSchem uses it from tag `v0.5.0`.
3. FerroSchem and FerroLayout keep their names.
4. The brand policy covers the four whole names. It claims no rights in "Ferro" by itself, and the names are not registered.
5. The app identifier is `org.ferromicro.ferroschem`. The assistant's key in the system keychain is stored under it too, so a key
   saved by a build from before this date has to be entered once more.
6. Records of the past (`HISTORY.md`, older ADRs, `ferrowave-split.md`) keep the old names; only their links are updated.
7. The repository secret `FERROWAVE_READ_TOKEN` keeps its name: it goes away once the repositories are public.
