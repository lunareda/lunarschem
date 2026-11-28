# Attribution

FerroSchem is licensed GPL-3.0-or-later. This file records code, formats and ideas taken from
other projects. Add a row whenever ported or copied material lands in the repo.

| Area in FerroSchem | Source project | Source files | License | Notes |
|---|---|---|---|---|
| `.sch`/`.sym` data model (`crates/core`) & format spec (`docs/01-eda-and-xschem/02-xschem-file-format.md`) | xschem (Stefan Frederik Schippers) | `src/xschem.h`, `src/save.c`, `xschem_library/devices/res.sym` | GPL-2.0-or-later | Clean-room Rust data structures modeling xschem's ASCII record format and layer constants (`LAYER_WIRE`, `LAYER_PIN`, etc.). |
| Xschem `{...}` string & `key=value` property lexer/writer (`crates/format/src/xschem/tokens.rs`) | xschem (Stefan Frederik Schippers) | `src/save.c` (`load_ascii_string`, `save_ascii_string`), `src/token.c` (`get_tok_value`) | GPL-2.0-or-later | Clean-room Rust port of xschem's braced-string escaping (`\\`, `\{`, `\}`) and `TOK_*` attribute state machine. |
| Xschem `.sym`/`.sch` record parser & writer (`crates/format/src/xschem/parser.rs`, `crates/format/src/xschem/writer.rs`) | xschem (Stefan Frederik Schippers) | `src/save.c` (`read_xschem_file`, `load_sym_def`, `write_xschem_file`, `save_embedded_symbol`, `load_line`/`save_line`, `load_box`/`save_box`, `load_arc`/`save_arc`, `load_polygon`/`save_polygon`, `load_text`/`save_text`, `load_wire`/`save_wire`, `load_inst`/`save_inst`) | GPL-2.0-or-later | Clean-room Rust parser and writer translating xschem ASCII records (`v`, `G`, `K`, `V`, `S`, `F`, `E`, `L`, `B`, `A`, `P`, `T`, `N`, `C`, `[...]`) to/from canonical `ferroschem-core` types. |
| 2D bounding boxes & symbol rotation/flip transforms (`crates/render/src/bbox.rs`) | xschem (Stefan Frederik Schippers) | `src/xschem.h` (`ROTATION`), `src/draw.c` (`arc_bbox`), `src/save.c` (`calc_symbol_bbox`) | GPL-2.0-or-later | Clean-room Rust port of xschem's instance flip/quarter-turn rotation transform, swept arc bounding box, and symbol body bounding box rules (`symbol_body_bounds`). |
| Hierarchical orient/mirror composition & `@prop` text substitution (`crates/render/src/transform.rs`, `crates/render/src/template.rs`, `crates/render/src/stroke_font.rs`) | xschem (Stefan Frederik Schippers) | `src/save.c` (`load_sym_def` LCC transform composition), `src/token.c` (`translate`, `substitute_predefined_token`), `src/draw.c` (`cairo_draw_string_line`) | GPL-2.0-or-later | Clean-room Rust port of dihedral `D4` transform composition (`Transform2d::compose`), `@prop`/`@#n:attr` template expansion (`expand_template`), and readable text orientation/anchor alignment (`readable_text_layout`). |
| Symbol point transform (`crates/core/src/geometry.rs`) & spatial/named connectivity extraction (`crates/netlist/src/geometry.rs`, `crates/netlist/src/connectivity.rs`) | xschem (Stefan Frederik Schippers) | `src/xschem.h` (`ROTATION`), `src/netlist.c` (`touch`, `wirecheck`, `name_nodes_of_pins_labels_and_propagate`, `name_unlabeled_nets`) | GPL-2.0-or-later | Clean-room Rust implementation of D4 pin coordinate transform and union-find wire/pin/label connectivity extraction (T-junctions, isolated `X`-crossings, mid-wire labels, globals/ports, and `#netN` filtering). |
| Bus/label expansion (`crates/netlist/src/bus.rs`) & `bus_tap` resolution (`crates/netlist/src/connectivity.rs`) | xschem (Stefan Frederik Schippers) | `src/expandlabel.y`, `src/netlist.c` (`instcheck` `bus_tap` derivation) | GPL-2.0-or-later | Clean-room bounded recursive-descent bus expression parser (`A[3:0]`, `A[3..0]`, `2*(A,B)`, `(A,B)*2`), `bus_tap` slice label derivation, and vectorized instance pin distribution. |

## Compatibility & Ported Reference Sources
- **xschem** ([Stefan Frederik Schippers](https://github.com/StefanSchippers/xschem), `GPL-2.0-or-later`):
  Referenced for `.sch`/`.sym` file-format compatibility (`save.c`), SPICE/Verilog/VHDL netlisting
  parity (`netlist.c`, `spice_netlist.c`), and label/bus expansion (`expandlabel.y`).

FerroSchem is an independent project and is not affiliated with or endorsed by xschem or its author.
