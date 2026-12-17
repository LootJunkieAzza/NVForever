# One wind for grass, trees, clouds and rain

What this covers: the prevailing wind everything outdoors is drawn with, the gusts it carries,
how grass gets cheaper with distance, and how rain is tied to the clouds it falls from. The
weather records drive all of it; nothing is keyed to a plugin or a weather's name.

All of it is one settings row, **Advanced weather** (`advanced-weather`, under Volumetric clouds;
`wind_field::advanced`). Off draws every part as before there was any of it. A switch while playing takes effect at the
start of the next frame, for everything in it at once; that frame still knows how the one before
was drawn (`nvf_weather.z`), and the cloud layers go over to the other clock's place whole, the
dome with its shadows.

Tags as in the spec notes: `[documented]`, `[observed]`, `[hypothesis]`, and `[design]` for our
own choices. Talks are cited by slide in presentation order; §7 lists what could be read.

## 1. Where things stood (main at 055c39e65e)

| What | Where | What it did |
|---|---|---|
| Wind strength | `fnv_world::sky::Weather::wind_speed`, blended over a fade in `tree::wind_vector` | 0-1 of WTHR DATA's byte; none indoors |
| Wind heading | `tree::wind_vector` | a code mod's vector, else SetWindDirection, else a fixed 120 degrees: WTHR has no heading `[observed]` |
| Grass waves | grass.wesl `deform` | a sine of the world position *projected on the heading*, so a turn moved every crest, the farther from the origin the farther; its travel speed came from the GRAS wave period, not from the wind |
| Trees | tree.wesl `rock` | a sine per tree, unrelated to the grass |
| Cloud dome | `sky::update_clouds` | ONAM rate x time along the mesh's U: neither wind speed nor heading |
| Cloud shadows, volumetric cover | `cloud_shadows::WindPhase`, `advance_drift` | followed the heading (integrated), not the speed |
| Archetype clouds | `cloud_archetypes::archetype_drift_uv` | the cover's drift plus a fixed 180/110 units/s that ignored the heading |
| Grass cost | grass.rs | instanced, one level of detail at every distance |
| Precipitation | weather_fx.rs, particles.rs | CPU particles about the camera; no wind, no roofs, nothing in the distance |

Already on the GPU: the grass plants' placing (48-byte records), all sway, fades and burning.
On the CPU: where plants stand, particles (simulated and rebuilt as a mesh every frame).

## 2. The wind (`wind_field.rs`, `wind_field.wesl`)

`tree::wind_vector` stays the one place that says what the wind is asked to be, with its
precedence: code mod, script heading, fixed heading. `WindState` follows it, easing a change in
over 1.5 s as a vector, so a reversal dies down and picks up again `[design]`.

- **Units**: directions are Bevy world (x, z), the way the wind blows to; game (x, y) is Bevy
  (x, -z). Strength 0-1. Gusts travel at 1,700 units/s at strength 1 `[design: 24 m/s]`.
- **Displacement** is the velocity summed over the game clock in f64, never velocity x elapsed.
  It stops when the game is paused and does not jump for waits or fast travel.
- **The gust field** is value noise fixed in the world, read at position minus displacement, in
  three bands of fixed power-of-two spacing. Weather and distance change the bands' *weights*,
  never their spacing (Feeley 64-66: scaling the coordinate makes features slide). The broad
  bands are the same for every plant, tree and level of detail; the ripples fade out by 4,000
  units, before they are too small to hold still. Uniform weather wind needs only the shared
  displacement, so Feeley's offset resets (69-82) are not used.
- **Getting it to the shaders.** Trees, shrubs, placed plants and rain streaks read it from the
  frame's globals (vendored `globals.wesl`: the wind and the displacement, now and a frame ago),
  so no material changes with the wind. Grass had its own way first and keeps it: a changed material is prepared again with everything drawn with
  it, which cost a third of the frame rate when done every frame `[observed: tree.rs]`. So a
  grass material holds a *segment*: displacement and time at the last change of wind, and the velocity
  since. The shader extrapolates with the frame's own time. A steady wind writes nothing but a
  new anchor every five minutes; a weather fade writes as often as it did before.
- The CPU has the same functions; a test runs the shader on the GPU and compares.

### Storms

The game's two thunderstorms (Honest Hearts) store a wind of 64, hardly over a clear day's 50
`[observed]`; drawn as stored, nothing blows. `wind_field::storminess` reads a thunderstorm from
the record: rain with lightning, more the more often it strikes. A thunderstorm's wind is at least
0.35 + 0.5 x that (about 0.7 for those two) `[design]`; a harder record, a code mod's wind and
every weather without rain or lightning keep their own. Scripts still read the record's value.
Lightning comes up to up to four times as often, at times with a second strike, and the distant rain
darkens and breaks into curtains.

### Trees, shrubs and placed plants

Everything that grows answers the gust through one function (`nvf_wind_push`), so it leans and
recovers together. What differs is how far: a shrub's top moves about 20 % of its height in a
usual breeze and about half in a storm, a big tree about a third of that. Plants bend and do not
stretch. A tree's own rock cycle is a small shiver within the lean.

- **SpeedTree** trees and shrubs (tree.wesl): the round desert shrub is placed 18,332 times.
- **Placed models** (plant_wind.wesl): creosote, yuccas, Joshua trees and the like are ordinary
  static models with no motion of their own `[observed]`. They are known by what their model and
  texture paths call them and by having cut-out foliage, so a mod's replacement at the same path
  works. Cacti, stumps and logs stay rigid.

### Clouds

No second clock: `cloud_shadows::cloud_seconds` is still the only one, kept in `WindState` and
run at `cloud_rate(strength)` seconds a second. That is 1 at wind speed 50, which most weathers
store, so each layer's authored ONAM speed, its parallax and its stillness (0 stays 0) are
unchanged there; 0.5 in still air, 1.6 at 127, at most 2 `[design: a square root, since stormy
weathers' own layer speeds already carry part of the hurry]`. CloudUpgrade.ini and a code mod's
cloud speed set the rate themselves and keep the plain clock.

Heading: the dome's overhead layers are plane projections `[observed: clouds.nif, layers 0 and
3]`, so their offset can run along the wind; the fit is made from whatever mesh is installed.
Layers 1 and 2 are bands around the horizon, where U runs round the compass and no offset can
follow one heading: they keep scrolling along U. An explicit calibration
(`NVF_PLAY_DEBUG_CLOUD_SHADOW`'s fourth part) still sets the shadows' and the volume's heading.

## 3. Grass by distance (`grass_lod.rs`)

The installed model is the only source at every distance. A shape's vertices are on the GPU once
and a chunk is drawn through an index mesh, so a level of detail is *another index list over the
same vertices*: positions, UVs, colours, sway weights and the texture are the original's by
construction, and a replaced mesh or texture reaches every level because nothing is stored apart
from it.

- **Geometry**: edges collapse onto existing vertices, each card or blade on its own, never
  across a UV seam or between pieces, keeping feet and tips. Each level knows its largest error
  in units and is used only where that error is under a pixel, so a switch needs no blend.
  Shapes that are already sparse get no further level. The game's own plants have 15 to 281
  triangles `[observed: fnvtool nif scene]`, so there most of the saving is density; the
  levels are for the far denser plants of grass mods.
- **Density**: each plant has a rank from its placement alone (the lattice square, texture and
  type), shared by all its shapes and lower where it stands alone. Beyond a distance the plants
  over a threshold sink away; the threshold falls slowly, so each farther set is part of the
  nearer one (Wohllaib 26 drops three of four at a tile's edge and names the coupling to tile
  size as a limit, 50). A chunk's records are sorted by rank, so fewer plants is a smaller
  existing bucket mesh.
- **Not built**: card impostors (Feeley 95-107), since no case yet shows the index lists to be
  too dear; visible-instance compaction (Wohllaib 11-14, 22), until a profile asks for it.
- Grass has roughness 1 and reflectance 0, so it has no highlight to sparkle in the wet
  (Wohllaib 33-39): nothing to filter.

`NVF_GRASS_MERGED=1` draws every plant whole, as before. `NVF_GRASS_LOD=0` does on the instanced
path.

### Shrubs, bushes and trees by distance

- **SpeedTree** (`tree_lod.rs`): the desert shrub has 1,995 leaf cards and some 4,200 bark
  triangles, and was drawn whole at any distance. Each farther level keeps a nested, evenly spread
  part of the cards, widened to keep the crown's cover inside its outline, and drops the thinnest
  twigs: about 60, 36, 22 and 13 % of the triangles.
- **Placed plants** (`plant_lod.rs`): reduced copies made while the model loads.
- Both switch where a level's error is about a pixel, by the view's focal length and height
  (scopes too), with hysteresis. `NVF_PLANT_LOD=0` draws them whole.

## 4. Rain from its clouds

- **Which weathers**: those whose own precipitation falls now and that are marked Rainy or Snow
  (flag or class); the Rainy flag alone is enough (Honest Hearts draws its rain by script). A
  dry overcast never rains; a model of unknown kind (ash, dust) gets its authored effect only.
- **In the distance** (`rain_haze.rs`): one full-screen draw walks the view ray below
  the cloud base and gathers haze where the cover above is dense. It is drawn over the sky and
  the land and under every other blended thing, so the drops close by keep their contrast. The cover is Cloud shadows'
  own image when there is one, read straight down (Bauer 19: rain fog from the cloud map's
  density, joined to the cloud by height), never along the sun: at sunset a cloud's shadow lies
  far from the rain. Without an image, storm cells of the gust noise move with the clouds' own
  drift. Lower samples lie farther downwind by the fall time.
- **Streaks around the camera** (`rain_streaks.rs`): wherever rain falls, up to 20,000 thin streaks
  drawn from the vertex index alone in a box that wraps about the camera. The gust field thins and
  thickens them, so sheets of rain sweep past. The wind's displacement is summed, never velocity x
  time. Beside a weather's own rain model there are fewer. `NVF_RAIN_STREAKS=0`.
- **Close by** (particles.rs): weather drops are drawn towards the air's horizontal velocity,
  frame-rate independent (Feeley 38-41); gravity and the authored launch stay. Only weather
  emitters take the wind; every other effect is as it was. Rain models fall faster than
  rain (Honest Hearts' reaches some 2,700 units/s, rain is about 900 `[observed: its NIF]`), so
  a fast drop takes as much more air: near drops and far shafts lean alike, at most 45 degrees.
- **Roofs**: a small world-anchored grid of the highest solid thing around the camera, a few
  rays a frame; drops below it are not drawn. Where a square is not known yet, they are.

## 5. Coupling to be careful with

Local disturbances (explosions, actors) are no part of this wind and cannot steer clouds.
Grass fire reads `tree::wind_vector` as before. Scripts read the same values as before.

## 6. Test aids

`NVF_PLAY_TEST_WIND=<0-1>[,<game degrees>]`, `NVF_PLAY_TEST_WIND=sweep[,<seconds>]`;
`NVF_WIND_FIELD=0`; `NVF_GRASS_LOD=0`; `NVF_PLANT_LOD=0`; `NVF_RAIN_STREAKS=0`; `NVF_GRASS_MERGED=1`; `NVF_RAIN_HAZE=0|cover|only`. Five
strengths to compare at: 0, 0.1, 0.2, 0.5, 1.

## 7. Sources

Read in full with notes: Bauer, *Creating the Atmospheric World of Red Dead Redemption 2*, and
Feeley, *Interactive Wind and Vegetation in God of War* (SIGGRAPH 2019). Wohllaib, *Procedural
Grass in Ghost of Tsushima* (GDC 2021): the slides are a draft with several placeholder pages;
its wind is from a public machine transcript. Rockenbeck, *Blowing from the West* (GDC 2021):
titles and diagrams only. The recordings were not watched. Everything here is our own code;
where a talk gives no number, the number is ours.
