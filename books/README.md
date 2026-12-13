# Books

Each book stands on its own. No book assumes that the reader knows this repository.

| Book | Status | Folder |
|---|---|---|
| Foundations of 2D CAD, Schematic Graphics & Rust UI | Complete | [`graphics-foundations/`](./graphics-foundations/) |
| From Schematic to Netlist | Complete ([outline](./schematic-to-netlist/OUTLINE.md)) | [`schematic-to-netlist/`](./schematic-to-netlist/) |

## Building

On macOS, with Python 3 and the Swift command line tools:

```sh
python3 books/graphics-foundations/build_kepub.py
python3 books/schematic-to-netlist/build_kepub.py
```

`common/` holds what the books share: the e-book builder, the style sheet and the figure helper.

## Licence

Copyright (c) 2026 Lokesh S.

- **Text and figures** (chapters, outlines, images, covers and the built e-books):
  [CC BY-SA 4.0](./LICENSE-CC-BY-SA-4.0.txt).
- **Code samples printed in the books:** [MIT](./LICENSE-MIT.txt).
- **Build scripts** (`*.py`, `*.swift`): GPL-3.0-or-later, like the rest of the repository.

Code samples are written for the books. Do not paste in code from the repository that was adapted
from a GPL project (see [`ATTRIBUTION.md`](../ATTRIBUTION.md)), because it cannot be offered under MIT.
