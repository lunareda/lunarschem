# ADR 0046: The family is LunarEDA

Status: Accepted (owner, 2026-12-26). Replaces the names in [ADR 0003](./0003-rename-to-ferroschem.md) and
[ADR 0045](./0045-ferromicro-and-ferrosignal.md).

## Context
A trademark application for "Ferro" is pending in the United States, and another project publishes chip-design tools as
FerroEDA. New names are cheapest before the first public release.

## Decision
1. The names are **LunarEDA** (the family, `github.com/lunareda`, `lunareda.org`), **LunarSchem**, **LunarLayout** and
   **LunarWave**: repositories, crates, programs and names on screen.

   | Before | Now |
   |---|---|
   | FerroMicro, earlier FerroEDA | LunarEDA |
   | FerroSchem | LunarSchem |
   | FerroLayout | LunarLayout |
   | FerroSignal, earlier FerroWave | LunarWave |

2. Native files end in `.lsch` and `.lsym` and start with `(lunarschem_sch` and `(lunarschem_sym`.
3. Older files still open: `.fsch` and `.fsym`, their old first words, `ferroschem.toml` and `ferroschem.local.toml`, saved
   histories, theme names and moved labels. A file saved in place keeps its name and gets the new
   first word; Save As suggests the new ending. A reference to `cell.fsym` finds
   `cell.lsym`, and the other way round.
4. The app identifier is `org.lunareda.lunarschem`. Settings folders and keychain entries follow it, so an assistant key has to
   be entered once more.
5. The icons share a full moon: each app draws its own subject on it.
6. Records of the past (`HISTORY.md`, older ADRs) keep the old names; only their links are updated.
7. The repository secrets are `LUNARWAVE_READ_TOKEN` and `LUNARSCHEM_UPDATE_KEY`.
