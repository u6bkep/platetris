# Print Packer — Design

Status: **draft 0.10, 2026-12-22**. Every step of section 11 has been
built: reading, shadows, nesting, writing, the command line, the
browser's search and a first version of the UI. Sections 1, 4 and 6 record
what the user ruled in conversation on 2026-12-21; section 2 records what
was read from real files and from the slicers' sources. Items tagged
**[ASSUMED]** rest on something not yet verified; items tagged **[OPEN]**
need a decision. Section 10 collects both.

## 1. Purpose

A person has a project file from a slicer with a few parts laid out on a
bed, and wants to print as many of them as one bed holds. Slicers arrange
parts quickly and loosely, by bounding shape. This tool reads the project,
works out each part's true outline on the bed, finds how many copies fit
when they are nested properly, and writes the project back with the copies
placed, for the slicer to open and slice.

### In scope for v1

- Reading a 3MF project saved by PrusaSlicer, or by Bambu Studio and its
  relatives (OrcaSlicer): the meshes, where each sits, which bed it is on,
  and the bed's size.
- A part's **shadow**: the outline of the part as it lies on the bed, seen
  from above (section 5).
- Nesting each bed on its own, to the largest number of copies of what was
  on it (section 4, "What the user asks for").
- Writing a 3MF the same slicer opens, with everything the tool did not
  need to change left as it was (section 7).
- One application, built two ways: for a browser, served as static files
  with no server of its own, and as a native program.
- A 2D view of each bed with its parts.

### Out of scope for v1

- A 3D view.
- Nesting in 3D: one part under another's overhang. Shadows never overlap.
- Printing one object at a time (`complete_objects`, "by object"): there
  the limit is the print head's clearance, not the shadow. The tool says so
  and does not nest such a project (section 6).
- Placing anything inside a part's hole (section 6, "What the engine cannot
  do").
- Beds that are not rectangles, the wipe tower, and areas of the bed the
  printer keeps for itself (section 10).
- Slicing, or anything else the slicer does.
- Keeping an opened project across a reload of the page. The page asks
  before work is lost (section 8).

## 2. What we know about the inputs

### Sample files

In `print-packer/examples/`, outside the repository:

| File | Written by | What it holds |
|---|---|---|
| `oven display mounts.3mf` | PrusaSlicer 2.9.7 | Four beds of an Original Prusa XL (360 × 360). Two parts: A (3,500 triangles, 12 instances) and B (6,166 triangles, 3 instances). Three beds hold 3 of A and 1 of B; the fourth holds 3 of A. |
| `paper_slicer_v2d_body.3mf` | PrusaSlicer 2.9.7 | One bed: a body (100,938 triangles) and a cover (70,052), one of each. |
| `paper_slicer_v2d_body_bambu.3mf` | Bambu Studio 02.08.02.60 | The same two parts on a Bambu Lab A1 (256 × 256). Plate 1: four bodies and four covers. Plate 2: one of each. |

The slicers' sources, for the rules the files do not state, are in
`print-packer/references/` (sparse checkouts: PrusaSlicer at tag
`version_2.9.7`, BambuStudio at `9d78c04`). They are AGPL: they are read
for what the format is, and no code is taken from them.

### What a 3MF is

A zip archive. `3D/3dmodel.model` is XML: `<resources>` holds `<object>`s,
each a `<mesh>` (vertices and triangles) or a list of `<component>`s
naming other objects with a transform; `<build>` holds `<item>`s, each an
object placed in the world with a transform. A transform is twelve numbers,
a 3 × 3 matrix by rows then a translation, applied to row vectors. The
model's `unit` attribute gives the length unit; every sample says
`millimeter`, and a model in another unit is refused. Each slicer adds
files of its own under `Metadata/`.

### PrusaSlicer

- **One model file.** Every mesh is inline in `3D/3dmodel.model` (13.7 MB
  for the paper slicer).
- **Instances are objects.** A part with n instances is its mesh object
  followed by n − 1 objects that each hold one `<component objectid=…/>`
  naming the mesh object; each of the n has a build item. In `oven display
  mounts.3mf`, object 1 is part A's mesh and objects 2 to 12 point at it;
  object 13 is part B's and 14, 15 point at it.
- **`Metadata/Slic3r_PE_model.config`** has one `<object>` per part, under
  the mesh object's id, with `instances_count` and the part's volumes
  (`volume_type`: `ModelPart` for what is printed).
- **`Metadata/Slic3r_PE.config`** is the print, filament and printer
  settings as `; key = value` lines. The bed is `bed_shape`, a polygon
  (`0x0,360x0,360x360,0x360`). Also read: `complete_objects`, `brim_width`,
  `skirts`, `skirt_distance`, `wipe_tower`.
- **Beds are positions, and nothing else.** No file says which bed an
  instance is on. Bed i is the bed moved by a whole number of strides in X
  and Y, and an instance is on the bed it lies over
  (`references/PrusaSlicer/src/libslic3r/MultipleBeds.cpp`):
  - the stride is the bed's size plus a gap of `min(100, 0.3 × the bed's
    diagonal)` millimetres: 460 for the XL, which the sample's positions
    bear out (items at x = 286 and x = 746);
  - bed indices fill a growing square: 0 is (0, 0), 1 is (1, 0), 2 is
    (0, 1), 3 is (1, 1), then the next ring (`index2grid_coords`);
  - projects from before 2.9.0 lie in one row with a gap of 0.2 × the
    bed's width (`m_legacy_layout`), and the slicer moves their instances
    to the grid as it loads them. It knows them by the model's
    `Application` metadata (`PrusaSlicer-2.8.1`). v1 refuses such a
    project and asks for it to be saved again by a current PrusaSlicer.
- **`Metadata/Prusa_Slicer_wipe_tower_information.xml`** has one line per
  bed with the wipe tower's place on it. In the samples it is the only
  place the number of beds shows.
- **Which bed an instance is on**, as the slicer works it out when it
  loads a project (`MultipleBeds::update_shown_beds`;
  `ModelObject::update_instances_print_volume_state` in `Model.cpp`;
  `BuildVolume::object_state`). A printed volume is on the first bed, in
  index order, that has one of its vertices over it (within 0.0001 mm, and
  not counting vertices under the bed's surface). An instance is on the bed
  of the first of its printed volumes that is on one. All 9 beds there can
  be are looked at, and the project has the beds up to the last one used:
  a bed between two used ones is there, empty. An instance over no bed is
  on none. `pp-3mf` does the same, but for two things: the slicer also
  counts the point where an edge passes down through the bed's surface,
  and for a bed that is not a rectangle it tests the bed's own shape.

### Bambu Studio and OrcaSlicer

- **Meshes are in files of their own**, `3D/Objects/object_N.model`. The
  main model's objects are lists of components with a `p:path` to the file
  and the mesh's id in it. Copies of a part are separate objects naming the
  same mesh: in the sample, objects 2, 3, 4, 5 and 11 all name object 1 of
  `object_1.model`. (The sample also carries `object_N.model` files with
  no mesh in them, left from the copies.)
- **`Metadata/model_settings.config`** has an `<object>` per object, with
  its name and `<part>`s (`subtype`: `normal_part` for what is printed).
- **Plates are stated.** The same file has a `<plate>` per plate, with
  `plater_id` and a `<model_instance>` per instance on it (`object_id`,
  `instance_id`, `identify_id`). It ends with an `<assemble>` list of every
  object's place in the assembly view. On reading, a plate keeps one
  instance per object (`references/BambuStudio/src/libslic3r/Format/bbs_3mf.cpp`,
  `obj_inst_map`, keyed by the object's id): a copy has to be an object of
  its own, as the sample's are. A plate may also carry a `print_sequence`
  of its own, which then stands in place of the project's
  (`PartPlate::get_real_print_seq`).
- **The plates' lists are not what Bambu Studio goes by.** As it opens a
  project it works out again which plate each instance is on, from where
  the instance is (`PartPlateList::reload_all_objects`; the lines that
  would take the lists are commented out, "we will rebuild later"). A file
  the slicer wrote agrees with its lists, and `pp-3mf` reads the lists. For
  writing, it is the positions that must be right.
- **Plates also have positions.** Plate i (from 0) is at column `i mod
  cols`, row `i div cols`, where `cols` is the square root of the number of
  plates, rounded up; its origin is `(col × 1.2 × width, −row × 1.2 ×
  depth)` (`references/BambuStudio/src/slic3r/GUI/PartPlate.cpp`,
  `compute_shape_position`). The sample bears it out: plate 2's body is at
  x = 479.2 on a 256 bed.
- **`Metadata/project_settings.config`** is JSON. The bed is
  `printable_area` (`["0x0","256x0","256x256","0x256"]`). Also read:
  `print_sequence` (`by layer` or `by object`), `brim_width`, `skirt_loops`,
  `skirt_distance`, `enable_prime_tower`, and `bed_exclude_area`, which is
  rectangles of four points each, each taken as the box around its four
  (`PartPlate::calc_bounding_boxes`).
- **What goes stale** when instances move: `Metadata/plate_N.json` (a
  bounding box and an area for each object; **[ASSUMED]** of its first
  layer as sliced, since the paper slicer's body, whose edges are rounded,
  is 69.0 × 110.7 there and 70.1 × 111.8 as a mesh, while a straight-sided
  part in another project agrees to the digit), the thumbnails (`plate_N.png`, `top_N.png`,
  `pick_N.png` and the rest), `Metadata/cut_information.xml` (a line per
  object) and, in a sliced project, the G-code.

## 3. Architecture

```
 3MF ──► read ──► project ──► shadow ──► nest (per bed) ──► placements ──► write ──► 3MF
          │        (section 4)  (5)        (6)                              (7)
          └──────────── every archive entry, kept as it came ───────────────┘
```

The seam is the **project** (section 4): beds, parts, instances and a bed's
size, the same for both slicers. Reading and writing know the two formats;
shadows, nesting and the UI know only the project.

### Repository layout

```
print-packer/
  main/                 git repository, main branch
  <branch>/             git worktrees, siblings of main, named for their branch
  examples/             sample 3MF files, not under version control
  references/           other people's repositories, checked out to read
```

```
main/
  Cargo.toml            workspace
  crates/
    pp-model/           the project's types; no I/O
    pp-3mf/             reading and writing both slicers' 3MF
    pp-shadow/          a mesh, placed, to its outline on the bed
    pp-nest/            the fixed-bed search and the engine adapter
    pp-cli/             the whole path from a file to a file, on the command line
    pp-web/             the search alone, built for a browser, for timing under Node
    pp-ui/              the damascene application, its browser host and native entry
  xtask/                builds what cargo alone does not: the browser's files
  tools/                scripts: timing the browser's build under Node
  docs/design.md
```

All exist. Tests
that need the sample files read `print-packer/examples/` and are skipped
when it is absent.

`pp-cli` was not asked for. It is here because the path from a file to a
file can be built, measured and checked in the slicers before there is a
UI, and stays useful afterwards. Put to the user on 2026-12-21 and not
objected to.

### What is taken from fabric-cutting

By copying, at fabric-cutting's `ba38392`: this tool stands alone and does
not depend on that repository.

- `fc-ui/src/host/`: the browser host (itself damascene-web, copied), with
  the browser's history following the app's, and files dropped or browsed.
- `fc-ui/src/pages/cutting/canvas.rs`: the view box, zoom about the
  pointer, pan, hit testing against outlines, the scene as one vector
  asset. The roll, the sheets and the labels are left behind.
- `fc-ui/src/{nav,route,leave,notice,theme}.rs` in shape: an app history,
  places parsed in one module, the question before unsaved work is left.
- `fc-ui/tests/common` and `tests/lint.rs`: the app driven as the host
  drives it, and every screen linted.
- `tools/web_shot.mjs`: headless Chrome, for looking at the browser build.
- `fc-nest/src/lib.rs` in shape: the engine behind one interface, the
  watcher, the edge margin got by giving the engine a larger strip.

damascene is taken at the revision fabric-cutting uses (the fork
`u6bkep/aetna`, `56a1dbb`), so that the copied host fits it. The native
build uses damascene's own host, `damascene-winit-wgpu`. It was assumed
to be enough as it is; the user's first run of it showed otherwise. What it
lacks is made here, in `pp-ui/src/window/` (section 8, "A window of its
own").

### What is not taken

fabric-cutting has a server: it nests, keeps the data, builds the UI and
serves it at every path. None of that is here, and four things follow.

- **The search runs beside the UI**, on a thread natively and in a Web
  Worker in the browser, behind one interface (section 8).
- **Places are in the address's fragment** (`#/bed/2`), since a static file
  server answers only for files that exist.
- **The build makes a folder**, `dist/`, of the page, its script and its
  wasm, each named by its content's hash, and the last two compressed
  beside them (section 8, "Built by"). The toolchain is stable: the
  nightly in fabric-cutting was for building the UI inside the server's
  build.
- **Files stay in the page.** An opened file is read into memory; an
  exported one is handed to the browser as a download from memory.

## 4. The project

### What the user asks for

Ruled 2026-12-21.

- **Each bed is its own job.** What is on a bed is a **set**. The tool
  finds the largest k for which k sets fit on the bed, and the output bed
  holds those k sets.
- **A bed with several parts states a ratio.** Three of A and one of B on a
  bed means the output holds 3k of A and k of B.
- **Parts on different beds are unrelated.** Each bed is filled with its
  own set; nothing moves between beds. Putting parts on separate beds is
  how the user says their ratio does not matter.
- **Every copy is placed on its own.** A set is a count, not a group that
  moves together.

So `oven display mounts.3mf` is four jobs, three of them "as many (3 A + 1 B)
as fit" and one "as many (3 A) as fit".

### Types

- **Project**: which slicer wrote it, the bed, the settings the tool reads
  (section 6, "Spacing"), the meshes, the instances and the beds. The
  archive it came from is `pp-3mf`'s to keep, for writing (section 7).
- **Bed** (a "plate" in Bambu Studio): its index, its origin in the
  slicer's world, the instances on it, and whether its objects are printed
  one at a time (PrusaSlicer says so for the whole project, Bambu Studio
  for each plate).
- **Instance**: its volumes, each some triangles of a mesh with what it
  is to the print (a part, a modifier and so on), and the transform that
  places them in the world.
- **Part**: instances are the same part when they name the same meshes and
  their transforms differ only by a turn about Z and a move. The same mesh
  lying flat and standing on end is two parts: they have different shadows.
  A bed's set is its count of instances by part. An instance marked not to
  be printed is in no set. A part is what the nester places; what is
  copied is an instance (section 7).
- **Placement**: a part, a turn about Z and a position on the bed. A
  placement and a source instance of the part give the new instance's
  transform; its height above the bed is the source's.

## 5. Shadows

A part's shadow is the union of its triangles, each moved by the
instance's transform and dropped onto the XY plane. Two parts whose shadows
do not overlap cannot touch when the printer prints layer by layer.

- **What counts.** The volumes that are printed (`ModelPart`,
  `normal_part`). Modifiers, support blockers and enforcers, and negative
  volumes are left out. Leaving a negative volume out makes the shadow no
  smaller than the truth. A volume of a kind the tool has not heard of is
  taken for a part, for the same reason.
- **Holes are filled.** The engine takes no holes (section 6), so the
  shadow is its outer boundary.
- **A part in several pieces** (one object whose volumes do not touch in
  the shadow) has more than one outer boundary. The engine is given their
  convex hull, which wastes the space between them (ruled 2026-12-21, a
  compromise for v1). Pieces that meet only at a point are pieces.

### The union

The triangles are not unioned one by one. Each, dropped onto the bed, is
made to run counter-clockwise, whichever way it faced; an edge that two of
them run along in opposite ways is then inside what the two cover, and is
taken away with its opposite. What is left are closed loops round each
sheet of triangles, which go round every point as many times as there are
triangles over it, and the union of what they go round at least once is
the shadow. The paper slicer's body, 100,938 triangles, leaves 2,314
edges in 66 loops.

- **Nothing is asked of the mesh.** It need not be closed, nor its
  triangles wound alike: a triangle counts whichever way it faces.
- **Every point dropped is put on a lattice**, 65,536 to the millimetre:
  a square of it is 15 millionths of a millimetre, about as finely as a
  mesh's 32-bit numbers place a vertex at a bed's size, and as the engine
  keeps a point. From there to the union all is in whole numbers and
  exact: which way a triangle runs, and whether two edges are one.
- **Edges are matched by where their ends fall on the lattice**, so the
  top and the foot of an upright wall match as well as the two sides of a
  shared edge, and still match when the wall is upright only but for
  rounding.
- **The loops are unioned by `i_overlay`** (which jagua-rs brings already,
  by way of `geo`), **on its 64-bit grid**, whose squares are some
  1e-17 mm on a bed: a hundred thousand million to one of the lattice's,
  and the lattice's points fall on it exactly. The union rounds only where
  edges cross, and by nothing that matters.
- **Why the lattice.** The union cannot be trusted with long edges that
  lie within a million or so of its squares of one another without being
  the same edge: it takes seconds over them, makes thousands of specks,
  or does not return. Numbers as they
  come from a transform are full of such edges (the two ends of a wall
  upright but for rounding; a part tipped a billionth of a degree from
  square), and so are meshes from CAD at the grain of the union's usual
  32-bit grid. Before the lattice, the 32-bit grid took 13 s over the
  paper slicer's body; the 64-bit grid took 2 ms over that and 44 s over
  four triangles of a face seen edge-on; and of 3,991 meshes tipped all
  but on edge, 9 ran past 5 s or out of memory and 12 more took up to
  4 s. On the lattice none of the 3,991 takes 4 ms, and either grid does
  the body in 19 ms.
- **A triangle narrower than two squares casts no shadow**: it stands on
  edge. A face seen edge-on drops to a line, and what the lattice leaves
  of its triangles are slivers a square or so wide.
- **A piece under a millionth of a square millimetre is not a piece**,
  and **points of a boundary within two squares of one another are one
  point**: where a corner lies within a square of another triangle's side
  the union gives three. A boundary is therefore true to its shadow
  within a few squares, some 5e-5 mm.
- **Each boundary is a simple polygon.** The union is asked for shapes
  valid by the OGC's rules, so a hole that touches the outside at one
  point is a hole, and filled, and not a bay with the boundary passing
  twice through the point.
- **The same instance gives the same outline every time, point for
  point.** The loops are walked in a fixed order.
- **A vertex that is nowhere is refused.** `pp-3mf` refuses a file with a
  vertex or a transform that is not a number ("nan" and "inf" are read as
  numbers); `pp-shadow` gives no shadow to an instance with a vertex more
  than a kilometre from the origin.
- **Not done: two solids of one object that meet along part of an edge.**
  Where one's corner falls partway along the other's side, the lattice
  can leave a crack a square wide between them, and they come out as two
  pieces and are given their hull. A mesh that is one closed surface has
  no such corners.
- **Not done: a surface with no thickness.** Seen edge-on it casts no
  shadow, and a little off edge-on a hairline a few squares wide, which
  stays on the boundary. Five of 63,000 random meshes left one.

### Fewer points

The true outline has a point for every facet of every curve. It is reduced
by two changes, each of which only ever adds to the outline: a point where
it turns inward is dropped and its neighbours joined across the notch; an
edge between two points where it turns outward is dropped and the edges
either side carried on until they meet. Each change adds a triangle, and
costs how far the furthest point of that triangle is from the outline as
it was. The cheaper are tried first, and each edge keeps how far it may
already lie outside, so that nothing ends further out than the tolerance,
however many changes are made.

A change is not made if the edge it lays would meet another part of the
outline. A slot narrower than the tolerance therefore stays open, however
narrow, and what lies behind it stays outside the outline: a small part
may be nested inside a clip's ring.

The engine then does much the same again as it takes each item in, by its
own measure (a tenth of a percent of the item's area), closes concavities
narrower than a hundredth of the item's width, and grows the item by half
the spacing (sparrow's settings, as fabric-cutting uses them).

What the samples come to, with the area each outline adds to its shadow:

| Part | Triangles | True outline | at 0.01 mm | at 0.05 mm | at 0.1 mm | at 0.2 mm |
|---|---|---|---|---|---|---|
| Paper slicer body | 100,938 | 645 points | 295, +0.002% | 176, +0.024% | 130, +0.053% | 93, +0.120% |
| Paper slicer cover | 70,052 | 228 | 71, +0.002% | 40, +0.042% | 32, +0.053% | 26, +0.087% |
| Oven mount (a cross) | 3,500 | 296 | 212, +0.003% | 102, +0.016% | 81, +0.025% | 58, +0.055% |
| Oven mount (a plate) | 6,166 | 152 | 106, +0.000% | 56, +0.000% | 40, +0.001% | 29, +0.002% |

A shadow takes under a millisecond for the oven mounts and 18 ms for the
body, natively and optimised, the union and the reducing together. The
reducing alone takes 13 ms for an outline of 10,000 points, 190 ms for
100,000 and 4 s for a million.

- The reducing is not the best there could be: a circle of radius 50 in
  720 points comes to 151 at 0.05 mm, where 70 would do. Each change is
  held to what it could at worst add to the changes before it.
- **[OPEN]** the tolerance. The tool starts at 0.05 mm. Step 3 showed
  that the count of points costs the search little, since the engine
  makes a coarser outline of its own (section 6): the tolerance is now a
  matter of how true the drawn outline looks and how much is drawn.

The shadow is of the mesh alone. What the slicer adds around a part is
covered by spacing (section 6).

## 6. Nesting

### The problem

Given a bed, a set, a spacing and the turns allowed, find the largest k and
a place for each of the k sets' copies so that no two shadows come within
the spacing of each other and none leaves the bed.

### Engine

`sparrow` on `jagua-rs`, as in fabric-cutting, at the revision pinned there
(`6186a79`, 2026-11-27). sparrow is MIT, jagua-rs MPL-2.0.

sparrow solves strip packing: a fixed set of items, a strip of fixed width,
the least length. That is not this problem, but its method is a series of
the question this problem asks: with the container fixed and the items
overlapping, can they be moved apart? (`Separator::separate`.) Its own loop
shortens the strip each time the answer is yes. Ours keeps the strip at the
bed's size and adds a set each time the answer is yes. It is built on
sparrow's public parts, with no fork (`crates/pp-nest/src/engine.rs`):
the workers that move parts, the tracker of what lies over what and the
search for a better place are sparrow's as they are. The separator's
outer loop alone is written again in `pp-nest`, after sparrow's, so that
it can be stopped (below).

- **The loop.** Start from the empty bed. For the next set, each copy is
  laid where it is clear of everything and nearest the bed's left and
  bottom, as sparrow lays its first layout. If every copy found such a
  place, that is a layout for one more set and nothing need be moved.
  Otherwise the copies with no clear place are put anywhere and the
  separator is asked to move everything apart. If it cannot, it is asked
  again from its nearest miss, with two copies thrown elsewhere, up to
  `tries` times; then the count stands.
- **Reported as found.** Every count that fits is given to the watcher
  with its layout as soon as it is found, so stopping at any moment keeps
  the best so far.
- **An upper bound.** The engine keeps half the spacing clear about every
  part; those areas cannot overlap and must lie on the bed, so the bed's
  area over a set's is a bound, and the search stops there. With the turns
  given one by one, a part that fits the bed in none of them ends the
  search before it starts. The bound is weak: it allows a third set on
  the oven mounts' beds, which two plates fill from side to side.
- **No more than 2,000 copies** on a bed. The engine keeps a number for
  every pair of copies, and several such tables at once.
- **A request must be a bed and parts.** A bed more than 10 m on a side,
  a point more than a kilometre from the frame's origin, a spacing that
  is no distance: each is refused before the engine sees it. The engine
  trusts what it is given, and given a bed of 1e14 mm it panics, and of
  1e30 mm it took 50 GB of memory before the kernel ended it.
- **Nothing the engine gives is taken on trust.** Every layout is
  measured without the engine before it is reported (`clearance`: the
  least distance between any two outlines, and from any outline to the
  bed's edge). Parts that touch are not clear, whatever spacing was
  asked, and a copy whose place is not a number is nowhere. One that
  measures short is not reported: the search ends
  there, says so, and keeps the last that measured true. So that none
  does, the engine is asked for a little more than the spacing:
  0.2% and 0.01 mm, and 2.5e-5 of the bed's diagonal. It rounds the
  corners of the room it keeps with flat cuts, it works in 32-bit
  numbers, and it drops a point of an outline nearer than a
  hundred-thousandth of the part's size to the point before. The cost is
  that a fit with less than that to spare is not found: squares of 32 mm,
  2 mm apart, do not go three across a bed of 100, and the bed is called
  full by area when a set would fit with 0.01 mm to spare.
- **What the engine needs of an outline.** It is given each outline about
  the outline's own middle, where its 32-bit numbers are finest (6e-6 mm
  for a part 100 mm across). Points too near together it drops, as above.
  What is left must not cross itself or pass twice through one point, or
  the engine refuses it; such a part is given as its convex hull instead,
  which is never too small, and the caller is told. None of the samples'
  outlines is refused, nor is a neck 1e-7 mm wide. An outline of more
  than 300 points is first made coarser by `pp_shadow::simplify`, since
  the engine's making of its own outline takes time as the cube of the
  points (a quarter of a second at 400, 18 s at 1,600, before the search
  or its time limit has begun). The samples' have 176 at most.
- **The engine's own outline.** The engine makes a coarser outline of each
  part for itself, never inside the one it is given: up to 0.1% more area,
  and narrow bays closed. This is left on, as sparrow has it. For the
  paper slicer's body and cover it makes 47 and 26 points of 176 and 40
  (266 and 125 once it has added the spacing's rounded corners), finds the
  same counts, and halves the time. With it, the tolerance of our own
  outlines (section 5) matters little to the search.
- **The same seed gives the same search**, three workers and all, unless
  it is cut short by its time or its watcher.
- **Stopping.** The time limit and the watcher are looked at before every
  round of moving parts apart, and a search runs over its limit by one
  round: 0.1 s at the worst in 800 random requests. This is why the
  separator's outer loop is `pp-nest`'s own. sparrow's looks only between
  bouts of 200 rounds and more, and under it searches ran 9 s over a limit
  of 1.5 s and 19 s over one of 2.5 s on an idle machine. The loop is
  sparrow's to the letter otherwise: it gives the same layouts, point for
  point, on every sample bed.
- **Any angle is sixteen angles to start from**, the part as it lies
  among them, each then turned a little. A part that lies on the bed only
  at an angle between two of them is given no place: a bar of 290 mm on a
  bed of 250 by 210, which fits from 33 to 44 degrees. A part on a
  project's bed lies as it was placed, which is one of the sixteen.
- **The engine is built without its own debug assertions**, in
  development as when shipped. One of them ("coordinate descent exceeded
  1000 evals") ended 2 of 700 ordinary searches in a panic.
- **In a browser there are no threads**, and the engine's three workers
  take their turns one after another. That is fast
  enough to be worth using: "In the browser", below.

### What it finds

On this machine, natively, optimised, three workers; spacing 2 mm, no
margin, any turn, outlines within 0.05 mm, three tries (2026-12-22).

| Bed | A set | Sets found | Of the bed | Last set found at | Search ended at |
|---|---|---|---|---|---|
| Oven mounts, beds 0 to 2 | 3 crosses, 1 plate | 2 | 61.8% | 0.03 s | 17 to 23 s |
| Oven mounts, bed 3 | 3 crosses | 8 | 40.4% | 1.0 s | 32 s |
| Paper slicer (PrusaSlicer, 360 mm) | 1 body, 1 cover | 13 | 78.0% | 4.5 s | 19 s |
| Paper slicer (Bambu Studio), plate 0 | 4 bodies, 4 covers | 1 | 47.5% | 0.03 s | 0.03 s, full by area |
| Paper slicer (Bambu Studio), plate 1 | 1 body, 1 cover | 6 | 71.2% | 0.03 s | 7 s |

- **Finding is quick and giving up is slow.** Most of a search is spent
  on the set that does not go in: each failed try is 2 to 15 s on these
  beds. Nothing found tells a set that cannot fit from one that has not
  yet: what is left overlapping after a failed try is as large for the
  14th set of the paper slicer, which never went in, as for the 13th,
  which usually does.
- **The last set is a matter of tries.** Over 30 seeds the paper slicer's
  13th set went in 27 times with three tries; over 10 seeds, 7 times on
  the first try. The crosses came to 8 sets and Bambu Studio's plate 1 to
  6 in 20 seeds of 20, and never to more.
- **Many small parts.** An L of 40, 20 and 10 mm on a 256 mm bed: 48 in
  2.3 s, 171 in 27 s, 544 in 45 s, with one try. Measuring a layout of 544
  takes 0.7 ms.
- **The crosses lie as they fall**: 24 on a bed, at 40% of it. Laid in
  rows by hand they would interlock. This is what the lattice below is
  for.

#### In the browser

The same search built for `wasm32-unknown-unknown` and run under Node 26
on this machine, one thread, three tries (2026-12-22). `cargo run -p xtask
-- web` builds it and `node tools/time_wasm.mjs project.3mf` times it.

| Bed | Sets found | Last set found at | Search ended at | Natively, three threads |
|---|---|---|---|---|
| Oven mounts, bed 1 | 2 | 0.08 s | 75 s | 0.03 s, 21 s |
| Oven mounts, bed 4 | 8 | 3.0 s | 113 s | 1.0 s, 32 s |
| Paper slicer (PrusaSlicer) | 13 | 7.6 s | 47 s | 4.5 s, 19 s |
| Paper slicer (Bambu Studio), plate 1 | 1 | 0.18 s | 0.2 s | 0.03 s, 0.03 s |
| Paper slicer (Bambu Studio), plate 2 | 6 | 0.19 s | 41 s | 0.03 s, 7 s |

- The counts are the same. The last set comes two to three times later
  than natively, and the search gives up later still: a minute or
  two (two and a half to six times later on the beds above), through which the
  user must be able to see the count and stop.
- Reading a project and casting its shadows are in those times: 0.2 s of
  the paper slicer's, which is 13.7 MB of XML.
- **Three workers there too.** Held to one core natively, over 10 seeds
  of the paper slicer's bed, three workers taking turns found the 13th
  set every time, at 6.5 s in the middle and 40 s to the end; one worker
  found it 8 times of 10, at 5.2 s and 26 s. The set found is worth more
  than the time.
- The wasm is 1.4 MB, from 1.6 MB before `wasm-opt`. That changes its
  size, not its speed: the same layouts, found at the same times (oven
  bed 4, three seeds, each way).

Tried and not kept, on the paper slicer's bed over 10 seeds, three tries
(run ten at a time, so their times are a little long):

- *A failed try begun again from the last layout that fitted, the set
  laid afresh.* The same counts; 52 s to the end against 42 s, and slower
  to the 13th set after a first miss.
- *Loose copies put where they overlap least before the separator
  starts.* No quicker to the 13th set (4.3 s against 3.6 s at the middle).
- *A separator that gives up sooner* (sparrow tries until 200 moves in a
  row gain nothing, three times over). At 100 and three times the 13th
  set was found in 7 of 10, at 100 and twice in 8, at 50 and three times
  in 5, against 10 of 10: the time saved is the last set lost.
- *The engine given our outline as it is, without making its own.* 13
  sets in 28 of 30 seeds against 27 of 30; 4.1 s to the 13th against
  2.9 s, and 41 s to the end against 21 s.

### Spacing, margin and turns

- **Spacing** between parts and **margin** to the bed's edge are the
  user's, in millimetres. The first values offered come from the project
  (ruled 2026-12-21; the rule set 2026-12-22, `pp_nest::offered`):
  - A brim lies about every part, so the spacing offered is twice the
    brim's width, and no less than 2 mm. Brims then touch at most.
  - A skirt goes once about everything, beyond the brims, so the margin
    offered is the brim's width and then the skirt's distance and its
    loops, each taken as 0.5 mm wide (the line's width is not read).
  - A brim the slicer sizes for itself (Bambu Studio's `auto_brim`) has
    no width in the settings and is offered no room. **[OPEN]** whether
    to warn of it.
  - All three samples are offered 2 mm and no margin.
- **Turns.** A part may turn about Z only. The user chooses per job: any
  angle, quarter turns, or none (as placed). Turning a part changes where
  its seams fall and how the cooling meets it, which is why none is
  offered. A quarter turn comes back from the engine as 90.0000025
  degrees and is made 90.

### What the engine cannot do

- **Holes.** jagua-rs 2.0.0 refuses an item with a hole
  (`io/import.rs:76`). Nothing is nested inside a ring.
- **Containers.** The strip is a rectangle. A bed of another shape, a wipe
  tower or an area the printer keeps cannot be given to it as they are.
  v1 nests as if the bed's whole rectangle were free, and warns when the
  project has a tower or a kept area (ruled 2026-12-21, a compromise for
  v1).

### What is refused

A bed set to print one object at a time is not nested: the shadows are
not what limits it. The tool says why.

### Deferred: a lattice to start from

The copies are of a few shapes, which a general nester makes nothing of.
Copies of one shape laid in a lattice are found at once and look orderly.
From the literature, not measured here: they are dense when hundreds fit,
and waste the edges when a handful fit. A mixed set does not tile simply.
A lattice could give the loop its starting k. It was not to be built
until the loop had been measured without it (section 12). Measured
(2026-12-22): the loop is quick to a count and the counts hold from seed
to seed, so a lattice is not needed for speed. Where it would gain is a
shape that interlocks only in rows, as the oven mounts' crosses do:
**[OPEN]** whether that is worth building, after v1.

## 7. Export

The output is the input archive with as little changed as can be.

- **Entries are copied through** as their compressed bytes, not unpacked
  and packed again: everything the tool does not understand comes out as
  it went in.
- **What is rewritten**: the build items and the objects that stand for
  instances, in `3D/3dmodel.model`; and the slicer's own record of them
  (`instances_count` in PrusaSlicer's model config; the `<object>`s and each
  plate's `<model_instance>`s in Bambu's). The XML is edited where it must
  change and otherwise passed through, attributes and unknown elements
  included.
- **Meshes are never written again.** A new instance names the mesh that
  is already there.
- **Every instance of the set is copied k times.** Two instances of one
  part may still differ in what the slicer keeps for each (in Bambu Studio
  each copy is an object with settings of its own, its filament among
  them). So the k sets' placements of a part are dealt out among the bed's
  instances of that part, k to each, and each new instance is a copy of
  the one it was dealt to.
- **Instances not to be printed** are in no set, and stay where they are.
- **A bed's place.** A placement on bed i is moved by that bed's origin
  (section 2) to give the instance's place in the slicer's world.
- **Beds not nested** come out as they went in.
- **How a layout becomes instances** (`Job::replicas` in `pp-nest`). A
  part's outline is the shadow of the first of the bed's instances of it,
  so a place for the outline is that instance's transform, less the
  bed's origin, turned, moved, and the origin put back. Every copy of
  the part lies so, whichever of the bed's instances it is a copy of; it
  keeps its own instance's height above the bed.
- **How it is written** (`pp_3mf::write`). Nothing is taken out of a
  file. An instance that is replaced stays, with its first copy's
  transform: one attribute's value changed, in its build item. Each
  further copy is a new object and a new build item, put in just before
  the tags that close the model's resources and its build, and the
  slicer's own record is added to. Every other byte is as it was, the
  instances that are kept among them, and the file's layout does not
  matter: the places are found by reading the XML, not by its lines.
  - *PrusaSlicer.* A further copy's object holds the part's object as
    its one component, as the slicer writes an instance, and its build
    item is the replaced instance's own with the object and transform
    changed. The part's `instances_count` is added to.
  - *Bambu Studio.* A further copy's object is the instance's object
    written again under a new id, with new `p:UUID`s that the file has
    not; its build item likewise; the source's `<object>` in
    `model_settings.config` is written again under the new id, and a
    `<model_instance>` is added to the source's plate.
  - New ids are above every id the file's resources have. A file with
    no id left, a build item inside another, or a Bambu Studio object
    with two build items is refused.
- **A bed that gains nothing is not written.** Where the search finds
  one set, which the bed holds already, or none, the bed comes out as it
  went in, and `print-packer` says so.
- **What goes stale** (section 2). For a plate that is written again,
  Bambu Studio's `Metadata/plate_N.json` and, in a sliced project, the
  plate's G-code are left out: G-code above all must not outlive the
  layout it was sliced from. The thumbnails are left in, and show the
  bed as it was until the slicer saves again. **[ASSUMED]** the slicers
  make all of these again; Bambu Studio's own sample has no
  `plate_2.json`.
- **What each slicer accepts**, found by giving it files edited by hand
  and having it save them again from its command line (2026-12-22,
  section 9):
  - PrusaSlicer 2.9.7 reads a part's instances the same whether each is
    an object of its own holding a component, as it writes them, or a
    build item naming the mesh object outright, and whatever
    `instances_count` says. The tool writes them as the slicer does.
  - Bambu Studio 02.08.02.60 takes a new object that is only in the main
    model, puts it on the plate it lies over, and gives it a name and
    settings of its own making. So that a copy keeps its source's name,
    filament and parts, the tool also copies the source's `<object>` in
    `model_settings.config` and lists the copy on its plate. Lines in
    `<assemble>` and `cut_information.xml` are not needed, and an
    `identify_id` of our choosing is accepted.

## 8. User interface

One application, 2D. Its design is not settled; this is what is fixed.

- **Places**: nothing open (drop a file, or browse for one), and a bed of
  the open project (`#/bed/{n}`). The browser's Back and Forward move
  between them.
- **The view** is the bed drawn to scale, origin at the bottom left as the
  slicers show it, with each part's shadow in its part's colour. Zoom, pan
  and picking are fabric-cutting's canvas.
- **The search** is started and stopped by the user, and the view follows
  it: each larger layout is shown as it is found, with its count.
- **One interface to the search**, two makings of it: a thread natively, a
  Web Worker in the browser running the same wasm. The worker is busy
  while it searches and cannot be told to stop, so Stop ends the worker;
  nothing is lost, since every layout found has already been sent. Wasm
  threads are not used: they need response headers a static host may not
  be able to set.
- **Unsaved work** is a layout found and not exported. The app asks before
  it is left, whether by a move within the app, by opening another file, or
  by closing or reloading the page (ruled 2026-12-21: an opened project is
  not kept across a reload, and the page asks first).

### How `pp-ui` is put together

Built (step 6, 2026-12-22) as below. What it looks like beyond this is
still open (section 10).

- **Files taken from fabric-cutting** (`crates/fc-ui/src` at `ba38392`),
  copied and then changed here:
  - `host/mod.rs`, `host/follow.rs`, `host/history.rs`, `host/files.rs`:
    the browser host. Changed: places are read from and written to the
    address's fragment (`#/bed/2`); a file dropped or browsed for is read
    into memory and handed to the app; a download is made from bytes the
    app holds; the search's worker is started and stopped.
  - `nav.rs` (the app's history), `theme.rs`, `pool.rs` (the browser
    build's allocator), `leave.rs` and `notice.rs` in shape.
  - `pages/cutting/canvas.rs` in shape, as `canvas.rs`: the view (a bed
    point at the canvas's corner and a scale), zoom about the pointer,
    pan, the scene as one vector asset, picking by outline. Its scene is
    a bed and the shadows on it, nothing of fabric.
- **Places** (`route.rs`): nothing open, and `Bed(n)`.
- **The app** (`app.rs`): the project open (its bytes, what was read of
  them, and for each bed its job, its settings, the best layout found
  and how its search stands), the history, the canvas's state, the
  question before unsaved work is left.
- **The search behind one interface** (`search.rs`): `start(bed,
  request)`, `stop()`, and what comes back, each larger layout and then
  how it ended. Natively a thread and a channel; in the browser a module
  worker that loads the same wasm, is sent the request, posts each
  layout, and is ended by Stop.
- **Screens** (`screens.rs`): nothing open (drop a project, or browse);
  a bed (its shadows as they lie, then as each layout found has them;
  spacing, margin and turns; Fill, Stop and Export; the beds as tabs).
  A bed is filled with the settings as they stand when Fill is pressed,
  and a layout found is kept until the bed is filled again. One search
  runs at a time: Fill on another bed stops it. Export gives the project
  with every bed that gained, named `<project> packed.3mf`.
- **A window of its own** (`src/window/`, native only) does for the app
  what the browser's host does, and what damascene's native host does not:
  - *Browse…* opens the desktop's own file chooser, through the `rfd`
    crate: on Linux the desktop portal's, over D-Bus. It starts in the
    folder of the project last opened.
  - *Files dragged onto the window* (`drops.rs`). winit 0.30 reports them
    on X11, Windows and macOS, and not on Wayland. There a second
    listener, on winit's own connection to the compositor and with a queue
    and a thread of its own, is told of drags as well.
  - *The desktop's colour scheme* (`scheme.rs`): on Linux the desktop
    portal's `color-scheme`, read at the start (waited for 300 ms at most)
    and followed as it changes. On Windows and macOS it is not asked yet,
    and the app is light. `DAMASCENE_COLOR_SCHEME` forces one.
  - What Export gives is saved beside the project that is open.
  All of this adds one crate to a Linux build (`rfd`): `wayland-client`
  and `zbus` were there already, for winit and for accessibility. `rfd`
  loads the system's libdbus when it is first needed, and turns to
  `zenity` where that or the portal is missing; with none of them Browse…
  only says so on stderr.
- **A file dragged over the window** is answered with "Drop to open", in
  the browser too; it can be let go anywhere.
- **The colour scheme is told to the app before a frame**
  (`Hosted::color_scheme`), as the theme is asked for before the frame is
  built. An app that learned it while building drew a change one frame
  late, and with nothing else to draw that frame did not come.
- **Built by** `cargo run -p xtask -- dist`: the page, its script, the
  worker's script and the wasm into `dist/`, each but the page named by
  its content's hash, and each named relatively, so that the folder is
  served from anywhere. As in fabric-cutting's server, the wasm is put
  through `wasm-opt` (the crate, so there is no tool to install): 15.9 MB
  becomes 13.6 MB. The script and the wasm are also written compressed
  beside themselves: the wasm is 4.2 MB with brotli (`.br`) and 5.7 MB with
  gzip (`.gz`). A static server has to be told to send those: Caddy's
  `file_server { precompressed br gzip }`, nginx's `brotli_static on` (a
  module of its own) and `gzip_static on`. gzip is there because a browser
  asks for brotli only over HTTPS and from localhost. The page shows how
  much of the wasm has come, counted after decompression.
  `.github/workflows/pages.yml` builds it on every push to `main` and
  publishes it to GitHub Pages, which cannot be told to send the
  compressed files and compresses as it sees fit. Natively `cargo
  run -p pp-ui --release -- project.3mf` (the binary is
  `print-packer-ui`), on `damascene-winit-wgpu`.
- **Tested** as fabric-cutting's is: the app driven as a host drives it,
  with no window (`tests/common`, `tests/bed.rs`: a project opened, a
  bed filled on a thread, the project exported and read back, the
  question before unsaved work), and every screen linted in four window
  sizes and both colour schemes (`tests/lint.rs`).
- **Seen in a browser**: `tools/web_shot.mjs` (fabric-cutting's) drives
  the page in headless Chrome. Served from `dist/` by a server of static
  files, it opened the oven mounts through the file chooser, went to
  `#/bed/4` by its tab, filled it in the worker (24 crosses in 6 s),
  stopped, and exported a project whose fourth bed reads back with 24
  (2026-12-22). This is run by hand; it is not a test.
- **Seen in a window of its own** (2026-12-22), in a headless compositor
  (sway) with a virtual pointer: a project dragged on from a GTK program
  was invited, not when dragged off again, and opened when dropped; text
  was refused, and could be dragged across the window to another program; a
  source that never delivers its files did not hold up the next drop; a
  file that is no project was explained; the scheme was
  followed as it changed, from the real portal. Browse… was run against a
  stand-in for the portal that answers as it does (cancelled, then a file
  chosen): the real portal's dialog did not show in that compositor, with
  or without this app.
- **Not yet seen**: the real file chooser opened by Browse…; Back and
  Forward in a browser, and a reload's question, which the host's own
  tests cover but no run here has shown.

## 9. Checks

- **The slicers are the judges of what we write.** PrusaSlicer 2.9.7,
  Bambu Studio 02.08.02.60 (as a flatpak, which sees only files under the
  home directory) and OrcaSlicer 2.4.2 are installed here. A written file
  passes when the slicer opens it, shows the instances where we put them
  on the beds we meant, and slices it. Each can be made to open a project
  and save it again without its window (2026-12-22):
  - `prusa-slicer --dont-arrange --export-3mf -o out.3mf in.3mf`, in a
    tenth of a second. What it saves has the model and
    `Slic3r_PE_model.config` but no settings, so `pp-3mf` will not read
    it as a project; its build items are compared instead.
  - `flatpak run com.bambulab.BambuStudio --outputdir dir --export-3mf
    out.3mf in.3mf`, in 3 s, with a `result.json` beside it. What it saves
    is a whole project, its plates worked out afresh from where the
    instances lie, which `pp-3mf` reads.
  - OrcaSlicer's command line refuses the Bambu Studio sample ("Param
    values in 3mf/config error"). Not looked into.
  Both also slice from there (`--export-gcode`; `--slice N`).
  `crates/pp-cli/tests/cli.rs` does all of this to what `print-packer`
  writes for the samples: each slicer saves it again with every instance
  on the bed it was put on, where it was put, and slices it. Those tests
  need the slicers and are run on request (`cargo test -p pp-cli --
  --ignored`, half a minute). Not looked into: which beds PrusaSlicer's
  command line slices of a project with several, and what either does
  with parts that overlap or lie off the bed.
- **The writer was tried on files made by hand**, by a reviewer
  (2026-12-22): 76 small projects laid out and filled in ways the
  slicers do not write. Nothing failed on a file laid out as the slicers
  lay theirs, and `Job::replicas` put 180 copies where their layouts had
  them. The first writer went by lines and wrote a changed part's
  instances afresh, and on other layouts it panicked, wrote XML that did
  not close, or dropped what lay between build items; it also let a new
  id meet another resource's, and overflowed on the greatest id. It was
  written again as section 7 has it. Against that: 63 of the 76 are
  written and read back right, 7 are refused with the reason, and the 6
  others are flagged only because a copy carries its source's own
  comments with it. The cases are kept in `review/2026-12-22-pp-write`,
  and the worst of them are tests (`crates/pp-3mf/tests/write.rs`).
- **Reading** is checked against the samples: the counts in section 2,
  and that every instance lies within the bed it was put on and rests on
  it (`crates/pp-3mf/tests/samples.rs`).
- **A file written and read again** gives the project that was written.
- **A layout** is checked apart from the engine: no two shadows nearer
  than the spacing, none nearer the bed's edge than the margin
  (`pp_nest::clearance`). The search does this to every layout before it
  reports it (section 6).
- **The nester was tried on requests made at random**, by a reviewer with
  a measure of its own (every pair of edges, no shortcuts) (2026-12-22).
  `clearance` agreed with that measure on 3.4 million layouts, and in
  4,700 requests and 35,800 layouts no two parts were nearer than asked,
  none nearer the edge, and no count or turn was wrong. What it found
  wrong was at the edges, and each is now a test:
  - the judge passed a copy whose place was not a number, parts lying
    over one another when no spacing was asked, and a part inside an
    outline that goes round twice;
  - a bed or part of absurd size took all the memory or panicked;
  - the engine's own debug assertion ended ordinary searches, in
    development builds only;
  - an outline of thousands of points held the search up for minutes;
  - a time limit was overrun by many times its length, and one too long
    to add to the clock panicked.
  It also showed what is now written down as limits in section 6: the
  sixteen angles, and the fits lost to the little more room asked for.
  Against the crate as mended: 800 random requests and 83 picked by hand
  pass. The search is kept beside the repository, in
  `review/2026-12-22-pp-nest`.
- **Shadows** are written as SVG to be looked at, and are no smaller than
  the boxes Bambu Studio recorded in `plate_1.json` (section 2).
- **What the shadow crate promises is tried on shapes made at random**:
  that a shadow neither loses nor gains area, that an outline is nowhere
  inside what it was made from, nowhere more than the tolerance outside
  it, and does not meet itself, and that neither takes long. A reviewer's
  search over some 380,000 shapes and meshes found seven faults in the
  first version (2026-12-22), and a search of meshes tipped all but on
  edge found the first mend of one of them wanting; sections 5 and 12 say
  what was changed. Against the crate as it is now, 239,000 outlines and
  63,000 meshes pass, none of the meshes taking 3 ms. Each fault is a
  test; three meshes that undid the union are kept
  (`crates/pp-shadow/tests/cases`); a few hundred random outlines are
  tried on every run. The searches themselves are kept beside the
  repository, in `review/2026-12-22-pp-shadow`, to be run again when the
  crate or the union changes.
- **The UI** is linted on every screen, as fabric-cutting's is.

**The window of its own** (`pp-ui/src/window/`) was read by a reviewer
against the protocol's text and the sources of wlroots, KWin and Mutter
(2026-12-22). No request it sends is an error, and the two readers of the
connection do not hold each other up. Found and mended: a drag of anything
but files ended when it crossed the window under wlroots, as its offer was
given up while the drag went on; a source that never closed its end
stopped every later drop; Export went to the folder of a project that had
been asked for and not opened; the window waited its full 300 ms for a
portal without the setting. The first two were made to happen, and after
the change did not. Left: should the desktop portal die with the file
chooser open, Browse… does nothing until the program is started again.

## 10. Assumptions and open questions

### To verify

- What each slicer makes again of what goes stale (section 7).
- Bambu Studio keeps a plate's width and depth as whole numbers
  (`PartPlate.hpp`, `int m_plate_width`), and `pp-3mf` uses the size as
  the settings give it: a printer whose `printable_area` is not whole
  millimetres would have its plates elsewhere. None seen.

### Open decisions

- **The wipe tower and the printer's own areas, after v1.** A
  multi-material print has a tower on each bed, and some printers keep a
  corner (`bed_exclude_area`). Giving the engine fixed obstacles is the
  proper answer and is not looked into.
- **The shadow's tolerance** (section 5). It matters little to the
  search (section 6); what is left is how the outline looks.
- **How long to go on.** A search spends most of its time failing to add
  the set after the last (section 6). The UI must show that it is still
  looking and let the user stop; how many tries it makes by default, and
  whether it stops itself after a time, are for step 6.
- **Beds that are not rectangles.** `pp-nest` refuses them. Nesting in
  the largest rectangle inside is the alternative.
- **A lattice for shapes that interlock** (section 6, "Deferred").
- **A brim the slicer sizes for itself** is offered no room (section 6,
  "Spacing").
- **A bed the user wants left alone.** Presumably a tick per bed.
- **What the UI looks like** beyond section 8.

## 11. Order of work

Each step ends with something that can be checked.

1. `pp-model` and `pp-3mf` reading: both formats to a project. Checked
   against the samples. **Done 2026-12-21**: the three samples and two
   more Bambu Studio projects read as section 2 says; the paper slicer
   (13.7 MB of XML) reads in 43 ms natively, optimised; the crate builds
   for `wasm32-unknown-unknown`. `cargo run -p pp-3mf --release --example
   describe -- file.3mf` says what a project holds.
2. `pp-shadow`. Checked by eye as SVG, and timed. **Done 2026-12-22**:
   section 5 has the counts and times. Every instance of every sample has
   an outline nowhere inside its shadow and nowhere more than the
   tolerance outside it (`crates/pp-shadow/tests/samples.rs`). `cargo run
   -p pp-shadow --release --example shadows -- file.3mf out.svg` draws a
   project's beds and shadows. A reviewer then tried it on shapes made at
   random and found seven faults; what was changed for each, and for an
   eighth found in mending them, is in sections 5 and 12.
3. `pp-nest`: the fixed-bed loop. Run natively on the samples. **Done
   2026-12-22**: section 6 has the counts and times, and what was tried
   on the way; section 9 has what a reviewer's random requests found. `cargo run -p pp-nest --release --example nest --
   file.3mf --svg out` fills a project's beds and draws them.
4. `pp-3mf` writing, and `pp-cli` joining the four. Checked by opening the
   output in the slicers. **Done 2026-12-22**: `cargo run -p pp-cli
   --release -- in.3mf -o out.3mf` (the binary is `print-packer`) fills
   every bed of a project; sections 7 and 9 say how it writes and how the
   slicers judge it.
5. The search built for wasm, single-threaded, and timed. **Done
   2026-12-22**: section 6, "In the browser". `crates/pp-web` is the search alone,
   for timing; the page's worker runs `pp-ui`'s own wasm (step 6).
6. `pp-ui`: the host and canvas brought over, the search behind its
   interface, then the screens. **A first version done 2026-12-22**:
   section 8 says what is built, how it was seen, and what has not been.
   `cargo run -p xtask -- dist` builds the page into `dist/`.

## 12. Decision log

| Decision | Because | Rejected |
|---|---|---|
| A part's outline is its shadow: every triangle dropped onto the bed (2026-12-21, the user's ruling). | Shadows that do not overlap cannot collide when printing by layer, whatever the parts' shapes above the bed. | A slice of the mesh at the bed: a part that widens as it rises would be given too little room. |
| Each bed is nested on its own; a bed's contents state a ratio; beds are unrelated (2026-12-21, the user's ruling). | The slicer's own beds are where a user already says what goes together. | A separate place in the tool to state quantities or ratios: a second thing to learn, and not in the file. |
| The engine is sparrow on jagua-rs, driven by a loop of our own that fixes the bed and adds sets (2026-12-21). | sparrow's method is already a series of "can these be separated in this container", which is this problem's question; it is Rust, runs in a browser, and fabric-cutting has used it. | sparrow as a black box, searching over k with a full strip-packing run for each: every probe starts again and shortens a strip nobody needs shortened. PackingSolver: C++, hard to join to a Rust wasm app, no measure of it against sparrow found. jagua-rs's own bin packing: its only optimiser is a reference left-bottom fill. libnest2d, as the slicers use: built for speed over density. SVGnest and Deepnest: less dense, fixed turns only (from memory, not measured). |
| A lattice of copies is not built first (2026-12-21). | It wastes the edges at the counts a print bed usually holds, and a mixed set does not tile simply; whether it helps as a start is a question for measurement. | Building it first: it would be the tool's first answer to the cases it is worst at. |
| The output is the input archive with only the instances' records rewritten. | "Metadata intact" then holds for everything, including what this tool has never heard of. | Reading the project into our own model and writing a fresh 3MF from it: whatever the model lacks is lost, silently. |
| No server; places in the address's fragment; the search in a worker. | The tool is to be served as static files. | Paths as places, as fabric-cutting has: they need a server that answers every path with the page. Wasm threads for the search: they need response headers a static host may not set. |
| An opened project is not kept across a reload; the page asks before work is lost (2026-12-21, the user's ruling). | Opening the file again is cheap, and the question covers the costly case. | Keeping the file in the browser's storage: more to build, and a stale copy to explain. |
| fabric-cutting's code is copied, not depended on. | This tool stands alone, and that repository is another project's. | A shared crate: neither project is settled enough to share a host or a canvas. |
| v1 nests on the bed's whole rectangle and warns of a wipe tower or a kept area; a part in several pieces is given to the engine as its convex hull; the first spacing offered comes from the brim and skirt (2026-12-21, the user's ruling on three compromises). | Each is the simple thing that is never wrong by overlap, only by waste or by a warning the user can act on. | Fixed obstacles in the engine, and items of several pieces: both need work in or around the engine that v1 can be judged without. |
| A PrusaSlicer project from before 2.9.0 is refused, with what to do about it (2026-12-22). | Its beds lie another way, the slicer moves its instances on loading, and there is no such file here to check a reading of it against. | Reading the old layout as well: a dozen lines, none of which could be tested, for files a current slicer rewrites on saving. Reading it with the current grid: instances on the wrong bed or on none, and nothing said. |
| Parts are for nesting; what is copied is an instance, each of a bed's instances k times (2026-12-22). | Two instances with one shadow can differ in what the slicer keeps for each, and a bed's set is of those instances. | Copying one instance of each part for all its copies: a red and a blue copy on the bed would come out all red. Telling such instances apart as parts: the nester would be given two items for one shape, and gains nothing by it. |
| The shadow is the union of the loops left when the triangles' shared edges are taken away, on a 64-bit grid (2026-12-22). | It is right for any mesh, and quick: 18 ms for 100,938 triangles. | Every triangle given to the union: the same answer from a hundred times the edges. The union on its usual 32-bit grid: 13 s for the same loops, and specks for pieces. Only the triangles that face up: half the work, and wrong for a mesh whose triangles are not wound alike. Drawing the triangles onto a grid of dots and tracing round them: sure and steady, and an outline a dot too large everywhere. |
| Points are put on a lattice of 2^-16 mm before the union, which works on a grid a hundred thousand million times finer; triangles narrower than two of the lattice's squares are left out (2026-12-22, after review). | The union cannot be trusted with long edges that lie very close without being the same edge. On the lattice two edges are the same or a square apart, and the union's own rounding is far below that. Measured in section 5. | Trusting the 64-bit grid alone, as the first version did: right for every sample, 44 s for a flat face tipped on edge. Leaving out only triangles narrower than an atom, the first mend: the face tipped exactly on edge was cured, and one tipped a billionth of a degree off was not, its edges 1e-11 mm apart. The union's grid as the lattice (its 32-bit grid, or any fixed one): its rounding is then as large as the gaps between edges, which is the 13 s. Another union: not looked for while this one, behind the lattice, passes every random mesh tried. |
| An outline is reduced only by changes that keep it from meeting itself, each costed by how far its new corner is from the edge it replaces (2026-12-22, after review). | Then the promise holds by construction: every point added is within the tolerance of the shadow, and nothing is closed in. | Letting the sides of a narrow slot grow across one another and taking the union afterwards, as the first version did: the union's outer boundary took in a room 30 mm from anything, behind a 0.2 mm slot. Costing a squared corner by its distance from the line of the edge dropped: beside a sharp point the corner lands far beyond the point, 25 mm out at a tolerance of 0.0015 mm in the worst found. |
| The loop lays each set where it is clear before it asks for anything to be moved, and a failed try goes on from its nearest miss; the separator and the engine's own outlines are as sparrow has them (2026-12-22). | Measured in section 6: most sets go in without moving anything, and each of these was the better of what was tried. | Beginning a failed try again from the last layout that fitted; putting loose copies where they overlap least first; a separator that gives up sooner; the engine without its own outlines. Section 6 has what each cost. |
| Every layout is measured without the engine before it is reported, and the engine is asked for a little more than the spacing (2026-12-22). | Two parts that touch are a failed print, and the engine's rounded corners, 32-bit numbers and dropped points each bring parts a few thousandths of a millimetre nearer than asked. Asked for 0.2% and some 0.02 mm more, what it gives measures no less than the spacing. | Trusting the engine: nothing would say so if a change to it, or to how it is driven, let parts touch. Measuring and allowing a tolerance: "no nearer than the spacing" would then not be what is promised. |
| The separator's outer loop is written again in `pp-nest`, after sparrow's, and looks at the time and the watcher before every round (2026-12-22, after review). sparrow's licence is kept in `LICENSES/sparrow`. | A time limit, or Stop outside a browser, must end a search when it says. The loop and its round are some 60 lines; everything they call is sparrow's own, public, and it gives the same layouts point for point. | sparrow's `separate` as it is: it looks at its terminator only between bouts, and ran 9 s over a limit of 1.5 s. Stopping it from the listener it reports to: the listener can say nothing back. A fork of sparrow: a second repository to keep, for one loop. |
| The engine is built without its debug assertions in development too (2026-12-22, after review). | Tests then run the engine that is shipped, and one of its assertions is a guess at how long a descent should take, which ordinary requests exceed. | Leaving them on: 2 of 700 random searches panicked in a development build and none when optimised for release. |
| No more than 2,000 copies on a bed (2026-12-22). | The engine's tables grow with the square of the count, several of them at once, and the browser has little memory to give. A print bed holds a few hundred parts (544 Ls of 10 mm on a 256 mm bed). | No bound: a dot of a part on a large bed would take the memory before it took the time. |
| The writer takes nothing out: the first copy of an instance is the instance, moved, and further copies are added after everything else (2026-12-22, after review). | An instance is an object with records in several files; moving it changes one attribute's value, and nothing this tool does not know of is disturbed. What is added goes where a closing tag begins, which is always a sound place. | Writing a changed part's instances all afresh, as the first PrusaSlicer writer did: the comments, strangers and attributes among them were lost, and its line-by-line placing broke files laid out otherwise. Taking Bambu Studio's objects out and writing all anew: every record of an object, in every file, would have to be found and removed. |
| Drags on Wayland are listened for on winit's own connection, by a listener of this tool's (2026-12-22). | A compositor tells a drag only to the program whose window it is over, on its connection. damascene's host already shares winit's this way to read colours, and it needs no crate that is not there. | Running under XWayland, where winit reports drops: blurred on a scaled display, and a setting the user would have to know of. Waiting for winit 0.31: damascene is on 0.30. Changing damascene: another project's workspace. |
| The file chooser is `rfd`; the colour scheme is read with `zbus` directly (2026-12-22). | `rfd` adds one crate and works on Windows and macOS too. The scheme is one call and one signal. | `ashpd` for both: 9 crates, a second `zbus` and tokio among them. `dark-light` for the scheme: 2 crates for those two calls; it is the thing to take if Windows and macOS are to follow theirs. |
| A bed on which the search finds no more than it holds comes out as it went in (2026-12-22). | The output is to be the input with as little changed as can be, and moving a set that already fits changes it for nothing. | Writing the one set where the search happened to lay it: the user's own arrangement lost, and nothing gained. |
| The slicers' sources are read for the format and nothing is copied from them. | They are AGPL, and the bed grid's rules are in no file. | Working the rules out from sample files alone: three files cannot show the ring order of beds or the legacy layout. |
