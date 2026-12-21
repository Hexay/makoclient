# Block mesh oracle (1.8.9)

Checks that Mako draws blocks exactly like the real 1.8.9 client: every block state, texture, light value and pixel.

```bash
tools/block-mesh-189.sh            # compare; records first if there is no recording
tools/block-mesh-189.sh --record   # record again: opens the real client for about a minute
```

The recording and all pictures go to `oracle-traces/`. They hold Mojang data: never commit them.

## What it compares

`tools/oracle-189` starts the real client, places test scenes and writes down what the client builds from them.
`crates/mako-difftest/tests/mesh_189` builds and draws the same world with Mako.

| Check | Compares |
| --- | --- |
| Blocks | Position, texture, texture coordinate, colour, light, render layer and diagonal of every quad |
| Mip levels | Every texture at every mip level |
| Light | The 16×16 light texture over dimension, time, gamma, torch flicker and night vision |
| Pixels | Views of the scenes, drawn with the matrices, fog and light of the real client |

The scenes hold every block state on its own, random mixes, connecting blocks, liquids, plants and generated terrain.
Each is built with several smooth lighting and graphics settings.

Not covered: chests, signs, other block entities, entities, particles, the sky and the camera.

## Finding a difference

- `oracle-traces/block-mesh-189-report.txt` lists the differing blocks by kind.
- `MAKO_MESH_SCENE=<name>` limits a run to one scene. `MAKO_MESH_CELL="x y z"` prints both sides of one block.
- `oracle-traces/block-pixels-189/` has our picture, the real one and the difference for each view.

## Limits

The block check allows for rounding only. The pixel check cannot ask for equal pictures: OpenGL and wgpu round the
edges of triangles and texels differently. A view fails when too many pixels differ, or when pixels differ together
with all their neighbours, because that is a patch and not an edge. The limits are in `pictures.rs`.

## Behaviour of the real client worth knowing

- **Light of a cell** is kept as its first reader saw it, and liquids read it differently. The build order (x, then y,
  then z) therefore decides some light values.
- **Smooth light** goes to the corners of a quad by their number, not their position, so the corner order shows.
- **Colours** are rounded down at every step, up to 1.2/255 below the exact value on leaves.
- **The light texture** has 8 bits per colour and is blended between its texels. The End ignores sky light. Night vision
  dims light that is already at its brightest, which turns it blue.
- **Hair-thin gaps** of 0.01 and 0.005 sixteenths keep fire and iron bars in front of the block behind them.
- **Translucent quads** are sorted from far to near in each section. The nearest 15 sections are sorted again when the
  camera has moved more than one block.
- **Recording:** sections full of liquid overflow the client's build buffers and kill its build thread, so
  `ChunkBuilds` enlarges them first.
