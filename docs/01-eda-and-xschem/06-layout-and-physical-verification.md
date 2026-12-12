# 06: Layout and Physical Verification

A schematic says *what* is connected. A **layout** says *where* every piece of metal, polysilicon and
diffusion goes on the chip. The factory makes only the layout, so it has to be checked against the
schematic and against the factory's rules.

## 1. What a layout file holds

- **Shapes on layers.** A transistor is not an object in the file; it appears where a polysilicon shape
  crosses a diffusion shape.
- **Cells and references.** A cell holds shapes and references to other cells. A memory draws one bit cell
  and refers to it a million times, as an *array*.
- **Database units.** Coordinates are whole numbers. The file says how long one unit is, usually 1 nm.

| Format | Written by | Layers | One file holds |
|---|---|---|---|
| GDSII (`.gds`) | every layout tool, and what the factory gets | numbers, `68/20` | all cells |
| Magic (`.mag`) | Magic | names, `metal1` | one cell; others are found by name |
| KLayout properties (`.lyp`) | PDKs | gives `68/20` the name `met1.drawing` and a colour | no shapes |

Magic measures in *lambda*, a length the technology sets (0.01 um for Sky130, 0.05 um for GF180MCU).
Magic's layers are also not the factory's: one Magic layer such as `ndiff` becomes several GDSII layers.
That is why the same inverter shows different layer lists in the two formats, but the same size.

Try it:

```sh
ferroschem-cli layout inspect $PDK_ROOT/sky130A/libs.ref/sky130_fd_sc_hd/gds/sky130_fd_sc_hd.gds \
  --cell sky130_fd_sc_hd__inv_2 --pdk sky130A
ferroschem-cli layout render <same file> --cell sky130_fd_sc_hd__dfxtp_1 --pdk sky130A -o flop.png
```
