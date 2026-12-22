# Joinery for SolidCraft

![Joinery overview](images/workshop-card.png)

Join the boards you have already drawn: pick two boards and Joinery cuts a box joint, a through dovetail, dowel holes or a half-lap between them as exact native geometry in [SolidCraft](https://solidcraft.io/), ready to print or to take to the workshop. The cut list tool turns any design into a list of parts with sizes, counts, board feet and a CSV for your spreadsheet.

**Requires SolidCraft 0.68.0 or newer.** If the install fails, update SolidCraft first.

## Install

1. **SolidCraft Workshop:** Open **[Joinery on SolidCraft Workshop](https://workshop.solidcraft.io/plugin/hainlein/joinery)** and click **Open in SolidCraft**.
2. **Or Install from URL:** In SolidCraft choose **Preferences › Plugins › Install from URL…** and enter:
   ```text
   Hainlein4711/solidcraft-joinery
   ```

The plugin requests no folder access, no command groups, and no network permissions.

## Tools

All five tools live under the **Joinery** drop-down in SolidCraft's **Model** tab:

| Tool | In the Joinery drop-down | Description |
|---|---|---|
| `joinery.box-joint` | **Box Joint** | Finger joint where the ends of two boards overlap at a right-angle corner: set the finger count or a finger width, the board that gets the first finger, and the clearance per side. |
| `joinery.dovetail` | **Through Dovetail** | Through dovetail at the same kind of corner: the tail board, slope `1:6` (hardwood), `1:8` (softwood) or a custom angle, the number of tails, the pin width, half-pins or half-tails at the edges, and the clearance. The tail profile is sketched and cut by extrusion. |
| `joinery.dowel-joint` | **Dowel Joint** | Dowel holes across a butt joint into both boards: `6`, `8` or `10 mm` dowels or a custom diameter, by count or by spacing, the depth into each board and the edge distance. The reply gives the dowel length to cut. |
| `joinery.half-lap` | **Half-Lap** | Two flush boards that cross, meet in a T or overlap at a corner each lose half their thickness where they overlap, with clearance at the notch sides. |
| `joinery.cut-list` | **Cut List** | Lists every body (or the picked ones) as length × width × thickness, groups identical parts, and gives the count, the total length per thickness, the volume and the board feet, as rows and as CSV text. Optionally adds the list to the design as a note. It changes no geometry. |

### What counts as a board

Joinery works on **boards that are boxes square to the X, Y and Z axes**. Each side of a board's bounding box must be a flat face of the board, so a board that already has a joint at its other end still counts, but a round, turned or tilted part is refused with a message that names it. Pick exactly two boards for a joint.

- **Box joint and dovetail:** model both boards running to the outside of the corner, so their ends overlap in a block as thick as the two boards. Joinery finds the corner from the two bounding boxes and refuses boards that do not touch, that only touch, or that meet in a T.
- **Dowel joint:** the end or edge of one board touches the face (or edge) of the other, without overlapping. The holes go square to the contact, in a row along its long side, centred across its short side. A hole must stay at least `1 mm` inside each board.
- **Half-lap:** both boards have the same thickness and lie flush where they overlap. **Board on top** keeps its upper half (towards +X, +Y or +Z across the boards); the other keeps its lower half.

### Clearance

Every joint has **Made for**: `3D print` sets the clearance to `0.15 mm` per side, `Wood` to `0`. Change **Clearance per side** to suit your printer or your saw. For box joints each slot is widened by half the clearance on each side, so each finger has the clearance on each side in its slot; dovetail sockets are widened by the clearance on each side of every tail; dowel holes grow by the clearance on each side; half-lap notches are wider by the clearance on each side.

### Run the tool again after the boards change

A joint is a set of ordinary cut features in the timeline. **SolidCraft does not re-run plugin tools**, so when you later change a board's size or position, undo the joint (or delete its features) and run the tool again.

### Cut list

The cut list reads each body's bounding box, so a jointed board is listed at its full stock size. Parts whose sizes agree to `0.1 mm` are one row. Board feet are length × width × thickness in inches divided by 144. **Units** switches the sizes to inches; volumes stay in cm³.

## In SolidCraft

![Joinery in SolidCraft](images/in-app.png)

## Previews

| Box joint (pulled apart) | Through dovetail (pulled apart) |
|---|---|
| ![Box joint](images/box-joint.png) | ![Through dovetail](images/dovetail.png) |

| Dowel joint (section through a dowel hole) | Half-lap (one board turned over) |
|---|---|
| ![Dowel joint in section](images/dowel-joint.png) | ![Half-lap](images/half-lap.png) |

## Build & Test

```sh
./build.sh
```

It runs the unit tests, builds the component, checks the package and runs every case in `joinery/tests/` (test designs included).

## Works well with

- **[Brackets](https://workshop.solidcraft.io/plugin/hainlein/brackets)** — Reinforce furniture and workshop corners with matching corner braces and shelf brackets.
- **[Wall Mounts](https://workshop.solidcraft.io/plugin/hainlein/wall-mounts)** — Hang jigs, racks, and shelves on French cleats, SKÅDIS, or pegboards.
- **[Tool Inserts](https://workshop.solidcraft.io/plugin/hainlein/tool-inserts)** — Build custom shadow-board inserts for jointed workshop drawers and trays.
- **[FDM Toolkit](https://workshop.solidcraft.io/plugin/hainlein/fdm-toolkit)** — Check printability and add heat-set inserts or nut pockets to 3D-printed joinery prototypes.

## Feedback

Missing a joint, or a joint does not fit? Leave a comment on the [SolidCraft Workshop page](https://workshop.solidcraft.io/plugin/hainlein/joinery) or open an issue on [GitHub Issues](https://github.com/Hainlein4711/solidcraft-joinery/issues). Every comment is read and answered.

## Support

[![Ko-fi](https://img.shields.io/badge/Ko--fi-support-FF5E5B.svg?logo=ko-fi&logoColor=white)](https://ko-fi.com/hainlein) [![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-support-FFDD00.svg?logo=buy-me-a-coffee&logoColor=black)](https://www.buymeacoffee.com/spookyger0)

Joinery is free and open-source (`MIT OR Apache-2.0`). If it saves you time or helps with your projects, you can optionally support its development on [Ko-fi](https://ko-fi.com/hainlein) or [Buy Me a Coffee](https://www.buymeacoffee.com/spookyger0).

## Licence

MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).
