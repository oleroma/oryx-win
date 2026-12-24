//! The playground's settings: what the sliders change. Each is one of the apps' own settings (as
//! oryx-win's `Physics` and `Gel` have them, with their defaults: Olex's swipely settings of
//! 2026-11-30), so a value found here means the same there. The engine's hidden numbers (tune.json)
//! are listed by the engine itself (`engine::tune::knobs_json`), not here.
//!
//! The liquid runs on the processor (as the apps run it today) or on the graphics chip
//! (`engine::gpu::liquid`, the physically based one), and both read the same settings, each
//! a real quantity, none doing what another does: the level's
//! Cell size (Performance), and the liquid's Viscosity, Flow index, Layer depth and Gravity. So the same settings
//! are the same liquid wherever it runs.

/// One slider.
pub struct Setting {
    pub group: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    /// The slider's step (0: smooth).
    pub step: f32,
    pub about: &'static str,
}

macro_rules! settings {
    ($( $id:ident = $group:literal $name:literal $label:literal $def:expr, $lo:expr, $hi:expr, $step:expr, $about:literal; )*) => {
        /// Each setting's place in [`SETTINGS`].
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum S { $($id),* }
        pub static SETTINGS: &[Setting] = &[
            $( Setting { group: $group, name: $name, label: $label, default: $def, min: $lo, max: $hi, step: $step, about: $about } ),*
        ];
    };
}

settings! {
    NU = "Liquid" "nu" "Viscosity" 0.012, 0.005, 5000.0, 0.0,
        "How thick the liquid is, mm² a second: water 1, olive oil 90, honey a few thousand; below 1 thinner than water. A thick liquid's eddies die sooner (one a millimetre wide lasts a tenth of a second in water, seconds only in a liquid a hundred times thinner) and the glass under it holds it harder.";
    FLOW = "Liquid" "flow" "Flow index" 2.0, 0.5, 2.0, 0.01,
        "1 plain (as water or oil); more thickens when stirred hard (as wet starch), less thins (as paint).";
    DEPTH = "Liquid" "depth" "Layer depth" 1.5, 0.2, 30.0, 0.1,
        "How deep the liquid is at rest, mm: the glass under it slows a thin layer (by 3 × viscosity / depth², and a liquid that thickens when stirred the harder the faster it slides), and its own eddies are as big as it is deep (Turbulence). A gas has no layer under it.";
    WAVE = "Liquid" "wave" "Wave speed" 6.64, 0.1, 5000.0, 0.0,
        "How fast its pressure waves run, mm a second: where the flow gathers it piles up and pushes back, the higher the slower they run. A liquid layer's run at √(g × depth): a real 1.5 mm layer's 121, a soft one's 6.6 (heaping high where pushed, sloshing slowly); a gas's at its speed of sound. At the slider's end (5000), sealed: it never piles up; past a few thousand a layer this thin looks sealed anyway.";
    TURBULENCE = "Liquid" "turbulence" "Turbulence" 1.0, 0.0, 5.0, 0.01,
        "How hard the layer's own 3D eddies (as big as it is deep) break its flow up, so big swirls fray instead of living on: 1 is real physics (the textbook model, Elder's), 0 a purely 2D flow, more is a cheat.";
    BACKSCATTER = "Liquid" "backscatter" "Backscatter" 0.3, 0.0, 2.0, 0.01,
        "How much of what Turbulence takes comes back as small swirls where the flow tears, so it stays lively: a model (stochastic backscatter), real turbulence gives some back, how much is a guess; 0 none, 1 all it took, more a cheat. The swirls are as wide as the layer is deep (Layer depth), as a layer's own eddies are, but at least 3 cells, the finest the grid can turn.";
    DRAG = "Liquid" "drag" "Drag" 0.0, 0.0, 10.0, 0.01,
        "How fast the flow slows by itself besides what its floor takes, a second (0 none): as air or a gas slows.";
    SWIRL = "Liquid" "swirl" "Swirl" 0.0, 0.0, 8.0, 0.01,
        "How hard the flow's own whirls are kept spinning (vorticity confinement: a cheat that puts back the curl the grid smears out), so it rolls into lasting curls; 0 none.";
    SWIRL_SIZE = "Liquid" "swirl_size" "Swirl size" 0.29, 0.29, 20.0, 0.01,
        "How wide the whirls Swirl keeps spinning are, mm: a size, so a smaller Cell size draws the same whirls sharper. (A grid can't hold a whirl smaller than a cell: on cells bigger than this they are a cell wide.)";
    SWIRL_ENERGY = "Liquid" "swirl_energy" "Swirl energy" 1.0, 0.0, 1.0, 0.01,
        "How much of the energy the flow's drag and viscosity take Swirl may put back, 0 to 1.";
    RISE = "Rise" "rise" "Rise" 0.0, -250.0, 250.0, 1.0,
        "How hard the fluid is pulled along the screen, mm a second² for each unit of it (below 0 the other way): smoke rising in air, or a liquid sliding as its glass tilts (with Rise across and down following the phone's gravity); round a ring, outward.";
    RISE_X = "Rise" "rise_x" "Rise across" 0.0, -1.0, 1.0, 0.01,
        "Which way it is pulled, across the screen (with Rise down; both 0: up the grid).";
    RISE_Y = "Rise" "rise_y" "Rise down" 0.0, -1.0, 1.0, 0.01,
        "Which way it is pulled, down the screen (with Rise across).";
    GRIP = "Solid" "grip" "Grip" 0.0, 0.0, 20.0, 0.01,
        "How fast flow along a solid's edge slows to the solid's own motion, a second (0 it slides freely): a record in a gas, a liquid's vessel walls.";
    CLING = "Solid" "cling" "Cling" 0.0, 0.0, 60.0, 0.1,
        "How fast what it carries settles toward the solid, mm a second at its edge (as fog settles), gathering in a layer round it.";
    SPIN = "Solid" "spin" "Spin" 0.0, -360.0, 360.0, 1.0,
        "How fast the solid spins, degrees a second (above 0 clockwise), dragging the fluid round by Grip: a record in its gas, a liquid's vessel turning round its middle.";
    SPARKLES = "Sparkles" "sparkles" "Brightness" 1.4, 0.0, 3.0, 0.01,
        "How bright the sparkles are.";
    SPARKLE_COUNT = "Sparkles" "sparkle_count" "How many" 2500.0, 0.0, 8000.0, 50.0,
        "How many sparkles ride the liquid at a level whose share of them is 1: each level carries its share (Performance).";
    SPARKLE_SIZE = "Sparkles" "sparkle_size" "Size" 1.21, 0.3, 3.0, 0.01,
        "How big each sparkle is.";
    TWINKLE = "Sparkles" "twinkle" "Twinkle" 1.0, 0.0, 1.0, 0.01,
        "How far the liquid tumbles each flake from lying flat.";
    FLAKE_GLOW = "Sparkles" "flake_glow" "Glow" 3.0, 0.0, 6.0, 0.01,
        "How much light they give off themselves.";
    LIQUID_HUE = "Base liquid" "liquid_hue" "Hue" 303.2, 0.0, 360.0, 1.0,
        "The colour of the liquid the shape holds, degrees round the colour wheel (Oryx's pink 303; swipely: each item's colour). The base liquid is a bucket like the others: what you pour takes its place by its share of the water, and what is left of it changes as you change it.";
    LIQUID_SATURATION = "Base liquid" "liquid_saturation" "Vividness" 0.584, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue (Oryx's pink 0.58).";
    LIQUID_DYE = "Base liquid" "liquid_dye" "Dye" 46.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink (its colour, solid).";
    GLOW_LIQUID = "Base liquid" "glow_liquid" "Glow" 1.29, 0.0, 4.0, 0.01,
        "How much its dye glows: it is fluorescent and gives off light in its colour as much as there is of it (0 none; with Dye 0 there is no dye to glow).";
    B1_HUE = "Bucket 1" "b1_hue" "Hue" 190.0, 0.0, 360.0, 1.0,
        "Bucket 1's colour, degrees round the colour wheel. As made: Plain ink.";
    B1_VIVID = "Bucket 1" "b1_vivid" "Vividness" 0.8, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B1_DYE = "Bucket 1" "b1_dye" "Dye" 70.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B1_GLOW = "Bucket 1" "b1_glow" "Glow" 1.3, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B1_RANDOM = "Bucket 1" "b1_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B2_HUE = "Bucket 2" "b2_hue" "Hue" 38.0, 0.0, 360.0, 1.0,
        "Bucket 2's colour, degrees round the colour wheel. As made: Amber ink.";
    B2_VIVID = "Bucket 2" "b2_vivid" "Vividness" 0.9, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B2_DYE = "Bucket 2" "b2_dye" "Dye" 85.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B2_GLOW = "Bucket 2" "b2_glow" "Glow" 0.4, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B2_RANDOM = "Bucket 2" "b2_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B3_HUE = "Bucket 3" "b3_hue" "Hue" 110.0, 0.0, 360.0, 1.0,
        "Bucket 3's colour, degrees round the colour wheel. As made: Green ink.";
    B3_VIVID = "Bucket 3" "b3_vivid" "Vividness" 0.75, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B3_DYE = "Bucket 3" "b3_dye" "Dye" 55.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B3_GLOW = "Bucket 3" "b3_glow" "Glow" 2.2, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B3_RANDOM = "Bucket 3" "b3_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B4_HUE = "Bucket 4" "b4_hue" "Hue" 280.0, 0.0, 360.0, 1.0,
        "Bucket 4's colour, degrees round the colour wheel. As made: Violet ink.";
    B4_VIVID = "Bucket 4" "b4_vivid" "Vividness" 0.6, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B4_DYE = "Bucket 4" "b4_dye" "Dye" 40.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B4_GLOW = "Bucket 4" "b4_glow" "Glow" 1.0, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B4_RANDOM = "Bucket 4" "b4_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B5_HUE = "Bucket 5" "b5_hue" "Hue" 0.0, 0.0, 360.0, 1.0,
        "Bucket 5's colour, degrees round the colour wheel. As made: Red ink.";
    B5_VIVID = "Bucket 5" "b5_vivid" "Vividness" 0.85, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B5_DYE = "Bucket 5" "b5_dye" "Dye" 70.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B5_GLOW = "Bucket 5" "b5_glow" "Glow" 0.5, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B5_RANDOM = "Bucket 5" "b5_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B6_HUE = "Bucket 6" "b6_hue" "Hue" 140.0, 0.0, 360.0, 1.0,
        "Bucket 6's colour, degrees round the colour wheel. As made: Green ink.";
    B6_VIVID = "Bucket 6" "b6_vivid" "Vividness" 0.75, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B6_DYE = "Bucket 6" "b6_dye" "Dye" 70.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B6_GLOW = "Bucket 6" "b6_glow" "Glow" 0.5, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B6_RANDOM = "Bucket 6" "b6_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B7_HUE = "Bucket 7" "b7_hue" "Hue" 225.0, 0.0, 360.0, 1.0,
        "Bucket 7's colour, degrees round the colour wheel. As made: Blue ink.";
    B7_VIVID = "Bucket 7" "b7_vivid" "Vividness" 0.8, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B7_DYE = "Bucket 7" "b7_dye" "Dye" 70.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B7_GLOW = "Bucket 7" "b7_glow" "Glow" 0.5, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B7_RANDOM = "Bucket 7" "b7_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    B8_HUE = "Bucket 8" "b8_hue" "Hue" 55.0, 0.0, 360.0, 1.0,
        "Bucket 8's colour, degrees round the colour wheel. As made: Yellow ink.";
    B8_VIVID = "Bucket 8" "b8_vivid" "Vividness" 0.9, 0.0, 1.0, 0.01,
        "How vivid its colour is: 0 white, 1 the pure hue.";
    B8_DYE = "Bucket 8" "b8_dye" "Dye" 70.0, 0.0, 100.0, 1.0,
        "How much dye it holds, %: 0 clear water, 100 full ink.";
    B8_GLOW = "Bucket 8" "b8_glow" "Glow" 0.5, 0.0, 4.0, 0.01,
        "How much its dye glows (fluorescent; 0 none).";
    B8_RANDOM = "Bucket 8" "b8_random" "Random colours" 0.0, 0.0, 1.0, 1.0,
        "On: each pour from it takes a new hue, as far from its last as can be, and keeps the rest of the bucket. Off: its own Hue.";
    BUCKETS = "Pouring" "buckets" "Buckets" 4.0, 1.0, 8.0, 1.0,
        "How many buckets there are (Goo lab adds and takes them away): taking one away turns its liquid in the water back into base liquid.";
    INK_BUCKET = "Pouring" "ink_bucket" "From bucket" 1.0, 1.0, 8.0, 1.0,
        "Which bucket a tap pours from.";
    INK_POUR = "Pouring" "ink_pour" "Pour" 1.0, 0.0, 2.0, 0.01,
        "How fast a pour comes in where you tap.";
    POUR_WIDTH = "Pouring" "pour_width" "Pour width" 7.7, 3.0, 40.0, 0.1,
        "How wide a pour comes in, in cells of the grid (7.7 cells of 1.82 px are 14 px): on the screen it is this many times the level's Cell size.";
    INK_SPREAD = "Pouring" "ink_spread" "Spread" 0.44, 0.0, 5.0, 0.01,
        "How fast what's poured blurs into what's round it, mm² a second.";
    INK_FADE = "Pouring" "ink_fade" "Fade" 0.0, 0.0, 60.0, 0.1,
        "How long what's poured takes to turn back into base liquid, seconds (0 never: it only spreads).";
    COLOUR_MIX = "Pouring" "colour_mix" "Colour mixing" 0.0, 0.0, 10.0, 0.01,
        "How fast the colours a gas carries mix besides its Spread, mm² a second.";
    GLOW_DEPTH = "Glow" "glow_depth" "From depth" 1.0, 0.0, 1.0, 0.01,
        "How much the glow follows the liquid's depth: 1 brighter where it heaps up and dimmer where it thins, as a real fluorescent layer; 0 even, whatever the depth.";
    GLOW_STIR = "Glow" "glow_stir" "From stirring" 3.0, 0.0, 6.0, 0.01,
        "How much brighter it glows where the water is stretched and sheared, as glowing plankton lights up where the sea is churned: what the water went through over the last half second, levelling off.";
    GLOW_SPEED = "Glow" "glow_speed" "From speed" 0.0, 0.0, 6.0, 0.01,
        "How much brighter it glows where the liquid moves fast, levelling off: a look, not physics (0 none).";
    CLOUD = "Body" "cloud" "Milky" 0.0, 0.0, 1.0, 0.01,
        "How milky the gel is.";
    FULLNESS = "Body" "fullness" "Fullness" 1.0, 0.0, 1.0, 0.01,
        "How full the gel's dome is.";
    FLOW_CLEAR = "Body" "flow_clear" "Flow clearness" -1.0, -1.0, 1.0, 0.01,
        "How moving liquid changes its colour's thickness (-1 thicker, 1 clearer).";
    CLEAR_THIN = "Body" "clear_thin" "Clear where thin" 3.0, 0.0, 3.0, 0.01,
        "How see-through the gel is where it is thin, in the lamp's light (needs Lamp).";
    SKIN_TIGHT = "Skin" "skin_tight" "Tightness" 0.5, 0.0, 1.0, 0.01,
        "How tight the membrane over the gel is. It adds to Gel body's Surface tension, as a real skin does.";
    GLOW = "Skin" "glow" "Skin glow" 0.88, 0.0, 2.0, 0.01,
        "How bright the glowing shell at the skin is.";
    GLOW_THICKNESS = "Skin" "glow_thickness" "Skin glow thickness" 0.005, 0.001, 0.1, 0.001,
        "How thick that shell is, as a share of the dot's radius.";
    GLOW_CLARITY = "Skin" "glow_clarity" "Skin glow clarity" 1.0, 0.0, 1.0, 0.01,
        "How clear the shell is (less is hazier along the edge).";
    BLOOM = "Skin" "bloom" "Edge bloom" 0.0, 0.0, 1.0, 0.01,
        "How much the edge blooms.";
    LAMP = "Light" "lamp" "Lamp" 0.0, 0.0, 100.0, 1.0,
        "How bright the lamp is, % (0 off: the goo shows only its own light).";
    LAMP_DIRECTION = "Light" "lamp_direction" "Direction" 359.0, 0.0, 359.0, 1.0,
        "Where the lamp stands round the dot, degrees.";
    LAMP_HEIGHT = "Light" "lamp_height" "Height" 13.0, 0.0, 90.0, 1.0,
        "How high the lamp stands, degrees.";
    AMBIENT = "Light" "ambient" "Room light" 0.0, 0.0, 100.0, 1.0,
        "How much light the room gives, %.";
    REFLECT = "Light" "reflect" "Metal" 1.0, 0.0, 1.0, 0.01,
        "How metallic its reflections are (needs Lamp).";
    FLAKE_REFLECT = "Light" "flake_reflect" "Sparkle mirror" 1.0, 0.0, 1.0, 0.01,
        "How much the sparkles mirror the lamp (needs Lamp).";
    SHAPE = "Shape" "shape" "Shape" 3.0, 0.0, 3.0, 1.0,
        "Circle, rounded square, pill, or Oryx's input as it opens (680 × 56 px, corners 28 px: Size leaves it as it is).";
    ZOOM = "Shape" "zoom" "Zoom" 1.0, 1.0, 8.0, 1.0,
        "Blows up the finished picture, each pixel a square this many across, as a photo editor zooms: the liquid, its grid and the picture stay at real size.";
    POOL = "Shape" "pool" "Size" 0.55, 0.2, 1.0, 0.01,
        "How much of the page the shape fills.";
    GEL_STIFFNESS = "Gel body" "gel_stiffness" "Stiffness" 400.0, 25.0, 400.0, 1.0,
        "How fast the gel body rings as it snaps from item to item, % (5 swings a second at 100 % with a liquid as heavy as water, slower with a heavier one: Density), as a spring with a weight on it.";
    GEL_SOFTNESS = "Gel body" "gel_softness" "Softness" 32.0, 0.0, 100.0, 1.0,
        "How much it squashes and stretches, %: drawn out along its path while it moves and flattened on landing, its area kept.";
    GEL_ELASTICITY = "Gel body" "gel_elasticity" "Elasticity" 38.0, 0.0, 100.0, 1.0,
        "How far it swings past the item and back, %. Elasticity and Softness at 0 keep it still.";
    GEL_DAMPING = "Gel body" "gel_damping" "Damping" 151.0, 10.0, 300.0, 1.0,
        "How soon its wobble settles, % (160 ms to 1/e at 100 %).";
    GEL_DENSITY = "Gel body" "gel_density" "Density" 137.0, 30.0, 300.0, 1.0,
        "How heavy the liquid in it is, % of water: a heavier one rings slower and holds its skin's pull less.";
    GEL_TENSION = "Gel body" "gel_tension" "Surface tension" 72.0, 0.0, 100.0, 1.0,
        "How hard the skin holds the body together, %: it rings its edge faster and keeps a drop toward the finger short and round. Skin › Tightness adds to it.";
    GEL_THROW = "Gel body" "gel_throw" "Throw from finger speed" 100.0, 0.0, 100.0, 1.0,
        "How much of each snap's kick comes from how fast the finger moves along the items, %: a medium swipe kicks as hard as always, a slow one softer, a fast one harder; 0 every snap the same.";
    GEL_MOMENTUM = "Gel body" "gel_momentum" "Momentum" 100.0, 0.0, 100.0, 1.0,
        "How much of the swing still going each new snap keeps, %: snaps in a row the same way build up, back and forth they cancel; 0 every snap starts fresh.";
    GEL_BUILD = "Gel body" "gel_build" "Max build-up" 400.0, 100.0, 400.0, 1.0,
        "How far snaps in a row may build the swing up, % of one snap.";
    GEL_RIM = "Gel body" "gel_rim" "Rim wobble" 100.0, 0.0, 100.0, 1.0,
        "Each snap also rings the edge in three and four lobes, as a bubble's or a jelly's, %; a thicker liquid settles them sooner.";
    GEL_LIQUID_RIM = "Gel body" "gel_liquid_rim" "Liquid pushes rim" 40.0, 0.0, 100.0, 1.0,
        "The liquid inside pushes its shell back, as water in a balloon, %: sloshing on after a snap it swings the body after it, and the edge bulges where it presses.";
    CARRY = "Moving" "carry" "Slosh when moved" 1.5, 0.0, 3.0, 0.01,
        "How hard moving the shape sloshes the liquid (Oryx's setting, 150%).";
    MOVE_SWIRLS = "Moving" "move_swirls" "Swirls when moved" 0.0, 0.0, 3.0, 0.01,
        "Random swirls all through the liquid while it moves (Oryx's first liquid's way).";
    SHAKE = "Moving" "shake" "Snap kick" 1.0, 0.0, 3.0, 0.01,
        "How hard each snap throws the liquid: a tab switch in Oryx, the dot snapping to an item in Swipely (1 as made, 0 none).";
    SNAP_SWIRL = "Moving" "snap_swirl" "Snap swirl size" 3.85, 3.0, 40.0, 0.05,
        "How wide the random swirls are that a throw leaves (a snap, a tab switch, a burst, Swirls when moved), in cells of the grid (3.85 cells of 1.82 px are 7 px): on the screen it is this many times the level's Cell size. They stir as much of the liquid at any size: small ones are many, big ones few. How hard they turn is Snap kick's.";
    FINGER_WIDTH = "Moving" "finger_width" "Finger width" 7.7, 3.0, 40.0, 0.1,
        "How wide a push at one spot is (a finger's, a typed character's at the caret, the stream's), across at half its strength, in cells of the grid (7.7 cells of 1.82 px are 14 px): on the screen it is this many times the level's Cell size. How hard it pushes is Finger grip's, Typing push's and Stream strength's.";
    FINGER_GRIP = "Moving" "finger_grip" "Finger grip" 0.8, 0.0, 2.0, 0.01,
        "How firmly a finger (or pointer) on the liquid drags it along as it moves: 1 its whole speed, against the liquid's weight; 0 a finger only parts it.";
    DRIFT = "Moving" "drift" "Drift" 0.0, 0.0, 4.0, 0.01,
        "A cheat: a slow wander that keeps the liquid moving while nothing touches it. 0 is a real liquid, which settles when left alone; Kept stirred adds to it.";
    STIRRED = "Moving" "stirred" "Kept stirred" 0.0, 0.0, 1.0, 0.01,
        "Something keeps the liquid stirred, as Oryx does while an answer is written: it drifts more (Drift).";
    STREAM = "Moving" "stream" "Stream strength" 1.0, 0.0, 3.0, 0.01,
        "How hard the right-button stream pushes out of the middle.";
    SURFACE = "Surface" "surface" "Surface pattern" 0.0, 0.0, 7.0, 1.0,
        "Swipely's surface relief: 0 none, 1 ripples, 2 frosted, 3 hammered, 4 cells, 5 caustics, 6 flow, 7 bubbles.";
    SURFACE_STRENGTH = "Surface" "surface_strength" "Surface strength" 0.5, 0.0, 1.0, 0.01,
        "How deep the pattern is (swipely's 50%).";
    SURFACE_SIZE = "Surface" "surface_size" "Surface size" 1.0, 0.25, 3.0, 0.01,
        "How big the pattern is, times 14 px.";
    SURFACE_FINGER = "Surface" "surface_finger" "Rings under the stream" 1.0, 0.0, 1.0, 1.0,
        "The pattern rings out where the right button presses, as under swipely's finger (1 on).";
    TEXT_SIZE = "Text" "text_size" "Text size" 20.0, 10.0, 90.0, 1.0,
        "How big the letters in the shape are, px (smaller when they wouldn't fit).";
    TYPING = "Text" "typing" "Typing push" 1.0, 0.0, 3.0, 0.01,
        "How hard each typed character pushes the liquid at the caret and swirls it (Oryx's, 1 as made).";
    SHALLOW = "Shallows" "shallow" "Depth" 0.4, 0.0, 1.0, 0.01,
        "How deep the water is over the app's text or icons, of its full depth: 1 unchanged (off), 0 none. The liquid passes there only as much as that depth lets it: at 0 none, so it goes round them; shallow, it rubs hard on the floor and squeezes in only where it's pushed hard. Drawn as a dip at every pixel.";
    SHALLOW_MERGE = "Shallows" "shallow_merge" "Merge" 6.0, 0.0, 40.0, 0.5,
        "How far the letters or an icon's picture join up, px: the shape grown by this much and shrunk back by as much, so the gaps between strokes and the holes in them close up to twice it across while its outline stays where it was (Olex 2026-12-16; one setting since 2026-12-17). 0 follows the shape exactly.";
    SHALLOW_MARGIN = "Shallows" "shallow_margin" "Margin" 6.0, 0.0, 40.0, 1.0,
        "How far round the shape (the letters or icon, merged) the shallows reach whole, px (screen-independent: dp on a phone); Depth slope takes them back to full depth past it.";
    SHALLOW_SOFT = "Shallows" "shallow_soft" "Depth slope" 0.3, 0.0, 1.0, 0.01,
        "How gently the floor slopes from the shallows' depth back to the liquid's full depth past the margin, for the flow and the drawn dip alike: 0 a hard step, 1 sloping over as far again as the shape's radius (an icon's, or half the letters' height).";
    SHALLOW_RISE = "Shallows" "shallow_rise" "Rise time" 0.0, 0.0, 3.0, 0.01,
        "How long the shallows take to come in when the liquid starts (a new swipe, or the launcher opening), s: the liquid first sloshes over everything, then the floor under the text or icons rises over this time and squeezes the water out (about two thirds of the way in this time, the rest soon after). Each newly active icon (Swipely's item) starts at full depth and sinks over it again; text, once in, follows the typing at once. 0: there at once.";
    POWER = "Performance" "power" "Power" 0.0, 0.0, 5.0, 1.0,
        "Which level below the engine runs at: Follow system (battery saver on: Battery saver; the system's performance mode: Smooth; else Balanced), or one level always. Light (for small panels on battery) and Ultra (for a device that needn't spare anything) are only ever picked here.";
    BRAKE = "Performance" "brake" "Bigger cells when slow" 1.0, 0.0, 1.0, 1.0,
        "When the device can't hold even 24 frames a second, the cells get bigger (one step, until the app starts again). Off: they stay as Cell size says, and the frame rate drops further.";
    LIGHT_FPS = "Performance" "light_fps" "Light: frame rate" 30.0, 24.0, 240.0, 1.0,
        "The most frames a second at this level (the screen's own rate caps it). The engine drops below it only when the device can't keep up, never under 24.";
    LIGHT_STEPS = "Performance" "light_steps" "Light: liquid steps" 30.0, 10.0, 240.0, 1.0,
        "The most times a second the liquid moves on at this level: at or above the frame rate, every frame; below it, frames in between show the liquid as it was.";
    LIGHT_DETAIL = "Performance" "light_detail" "Light: cell size" 4.0, 0.5, 8.0, 0.01,
        "How big a cell of the grid the liquid is worked out on is at this level, px: smaller is finer and costs more (half as big, four times the cells). It alone sets the grid, up to Most cells. The liquid stays the same, drawn sharper or softer, but Finger width, Pour width and Snap swirl size are counted in these cells and follow it.";
    LIGHT_MOST_CELLS = "Performance" "light_most_cells" "Light: most cells" 250000.0, 20000.0, 1000000.0, 10000.0,
        "The most cells the grid may have at this level: a shape so big that Cell size would need more gets bigger cells instead (the size in use shows by Cell size). On the processor at most 40,000, whatever this says.";
    LIGHT_SPARKLES = "Performance" "light_sparkles" "Light: sparkles" 0.0, 0.0, 1.0, 0.01,
        "The share of the sparkles the liquid carries at this level (0: none, and nothing is spent on them).";
    SAVER_FPS = "Performance" "saver_fps" "Battery saver: frame rate" 30.0, 24.0, 240.0, 1.0,
        "The most frames a second at this level (the screen's own rate caps it). The engine drops below it only when the device can't keep up, never under 24.";
    SAVER_STEPS = "Performance" "saver_steps" "Battery saver: liquid steps" 30.0, 10.0, 240.0, 1.0,
        "The most times a second the liquid moves on at this level: at or above the frame rate, every frame; below it, frames in between show the liquid as it was.";
    SAVER_DETAIL = "Performance" "saver_detail" "Battery saver: cell size" 2.6, 0.5, 8.0, 0.01,
        "How big a cell of the grid the liquid is worked out on is at this level, px: smaller is finer and costs more (half as big, four times the cells). It alone sets the grid, up to Most cells. The liquid stays the same, drawn sharper or softer, but Finger width, Pour width and Snap swirl size are counted in these cells and follow it.";
    SAVER_MOST_CELLS = "Performance" "saver_most_cells" "Battery saver: most cells" 250000.0, 20000.0, 1000000.0, 10000.0,
        "The most cells the grid may have at this level: a shape so big that Cell size would need more gets bigger cells instead (the size in use shows by Cell size). On the processor at most 40,000, whatever this says.";
    SAVER_SPARKLES = "Performance" "saver_sparkles" "Battery saver: sparkles" 0.5, 0.1, 1.0, 0.01,
        "The share of the sparkles the liquid carries at this level.";
    BALANCED_FPS = "Performance" "balanced_fps" "Balanced: frame rate" 240.0, 24.0, 240.0, 1.0,
        "The most frames a second at this level (the screen's own rate caps it). The engine drops below it only when the device can't keep up, never under 24.";
    BALANCED_STEPS = "Performance" "balanced_steps" "Balanced: liquid steps" 240.0, 10.0, 240.0, 1.0,
        "The most times a second the liquid moves on at this level: at or above the frame rate, every frame; below it, frames in between show the liquid as it was.";
    DETAIL = "Performance" "detail" "Balanced: cell size" 1.82, 0.5, 8.0, 0.01,
        "How big a cell of the grid the liquid is worked out on is at this level, px: smaller is finer and costs more (half as big, four times the cells). It alone sets the grid, up to Most cells. The liquid stays the same, drawn sharper or softer, but Finger width, Pour width and Snap swirl size are counted in these cells and follow it.";
    BALANCED_MOST_CELLS = "Performance" "balanced_most_cells" "Balanced: most cells" 250000.0, 20000.0, 1000000.0, 10000.0,
        "The most cells the grid may have at this level: a shape so big that Cell size would need more gets bigger cells instead (the size in use shows by Cell size). On the processor at most 40,000, whatever this says.";
    BALANCED_SPARKLES = "Performance" "balanced_sparkles" "Balanced: sparkles" 1.0, 0.1, 1.0, 0.01,
        "The share of the sparkles the liquid carries at this level.";
    SMOOTH_FPS = "Performance" "smooth_fps" "Smooth: frame rate" 240.0, 24.0, 240.0, 1.0,
        "The most frames a second at this level (the screen's own rate caps it). The engine drops below it only when the device can't keep up, never under 24.";
    SMOOTH_STEPS = "Performance" "smooth_steps" "Smooth: liquid steps" 240.0, 10.0, 240.0, 1.0,
        "The most times a second the liquid moves on at this level: at or above the frame rate, every frame; below it, frames in between show the liquid as it was.";
    SMOOTH_DETAIL = "Performance" "smooth_detail" "Smooth: cell size" 1.3, 0.5, 8.0, 0.01,
        "How big a cell of the grid the liquid is worked out on is at this level, px: smaller is finer and costs more (half as big, four times the cells). It alone sets the grid, up to Most cells. The liquid stays the same, drawn sharper or softer, but Finger width, Pour width and Snap swirl size are counted in these cells and follow it.";
    SMOOTH_MOST_CELLS = "Performance" "smooth_most_cells" "Smooth: most cells" 250000.0, 20000.0, 1000000.0, 10000.0,
        "The most cells the grid may have at this level: a shape so big that Cell size would need more gets bigger cells instead (the size in use shows by Cell size). On the processor at most 40,000, whatever this says.";
    SMOOTH_SPARKLES = "Performance" "smooth_sparkles" "Smooth: sparkles" 1.0, 0.1, 1.0, 0.01,
        "The share of the sparkles the liquid carries at this level.";
    ULTRA_FPS = "Performance" "ultra_fps" "Ultra: frame rate" 240.0, 24.0, 240.0, 1.0,
        "The most frames a second at this level (the screen's own rate caps it). The engine drops below it only when the device can't keep up, never under 24.";
    ULTRA_STEPS = "Performance" "ultra_steps" "Ultra: liquid steps" 240.0, 10.0, 240.0, 1.0,
        "The most times a second the liquid moves on at this level: at or above the frame rate, every frame; below it, frames in between show the liquid as it was.";
    ULTRA_DETAIL = "Performance" "ultra_detail" "Ultra: cell size" 0.8, 0.5, 8.0, 0.01,
        "How big a cell of the grid the liquid is worked out on is at this level, px: smaller is finer and costs more (half as big, four times the cells). It alone sets the grid, up to Most cells. The liquid stays the same, drawn sharper or softer, but Finger width, Pour width and Snap swirl size are counted in these cells and follow it.";
    ULTRA_MOST_CELLS = "Performance" "ultra_most_cells" "Ultra: most cells" 1000000.0, 20000.0, 1000000.0, 10000.0,
        "The most cells the grid may have at this level: a shape so big that Cell size would need more gets bigger cells instead (the size in use shows by Cell size). On the processor at most 40,000, whatever this says.";
    ULTRA_SPARKLES = "Performance" "ultra_sparkles" "Ultra: sparkles" 1.0, 0.0, 3.0, 0.01,
        "The share of the sparkles the liquid carries at this level: 1 as many as Smooth, 3 three times as many.";
}

/// Each bucket's settings, in order from its Hue (Bucket 1's at [`S::B1_HUE`], the next's after).
pub const BUCKET_SETTINGS: usize = 5;
/// Where a bucket's Random colours sits among its settings (after its Hue).
pub const RANDOM: usize = 4;
/// The most buckets there may be (each has its settings, Bucket 1 to 8).
pub const MOST_BUCKETS: usize = 8;

impl S {
    pub fn of(i: usize) -> Option<S> {
        (i < SETTINGS.len()).then(|| {
            // SAFETY: S is repr(usize) with one variant per SETTINGS entry, in order.
            unsafe { std::mem::transmute::<usize, S>(i) }
        })
    }
}

/// Goo lab's own controls, not the goo's: no app profile holds them.
pub const LAB_ONLY: [&str; 5] = ["shape", "zoom", "pool", "stream", "text_size"];

/// Whether setting `name` is one of Goo lab's own controls ([`LAB_ONLY`]), or one of the
/// buckets': how many there are (Pouring › Buckets), which one pours (From bucket) and each
/// one's own (Bucket 1 to 8). The buckets are Goo lab's, to test liquids mixing (Olex
/// 2026-12-18: "its just a feature to test liquid mixing in goolab"): an app has its one
/// liquid (Base liquid), and what it pours is that liquid in the item's own colour.
pub fn lab_only(name: &str) -> bool {
    LAB_ONLY.contains(&name) || name == "buckets" || name == "ink_bucket" || bucket_own(name)
}

/// Whether setting `name` is one of a bucket's own ("b1_hue" to "b8_random").
fn bucket_own(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() > 3 && b[0] == b'b' && (b'1'..=b'8').contains(&b[1]) && b[2] == b'_'
}

/// The names of a setting's values, when it is a choice (its value is the place in the list): the
/// one list every app's settings page shows, so a new choice reaches the apps with the engine.
pub fn options(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "shape" => Some(&["Circle", "Square", "Pill", "Oryx"]),
        "surface" => Some(&[
            "None", "Ripples", "Frosted", "Hammered", "Cells", "Caustics", "Flow", "Bubbles",
        ]),
        "power" => Some(super::perf::POWER_OPTIONS),
        _ => None,
    }
}

/// The settings a liquid layer has no use for: nothing it carries settles onto a solid inside
/// it (Cling: it has none, only its vessel's walls), and its colours are its buckets' own, mixed
/// by Spread (Colour mixing is a gas's: its colour rides apart from how much gas there is). A
/// gas uses them ([`super::gas`]). Every other setting works the same in both (Olex 2026-12-18:
/// "nothing that controls simulation should be app specific").
pub const NOT_LIQUID: [S; 2] = [S::CLING, S::COLOUR_MIX];

/// Waves this fast or faster are a sealed fluid's (Liquid › Wave speed at its slider's end): it
/// never piles up.
pub fn wave_of(mm_a_second: f32) -> f32 {
    let most = SETTINGS[S::WAVE as usize].max;
    if mm_a_second >= most {
        0.0
    } else {
        mm_a_second.max(0.0)
    }
}

/// Whether the liquid layer uses setting `name` (all but [`NOT_LIQUID`]).
pub fn liquid_uses(name: &str) -> bool {
    !NOT_LIQUID
        .iter()
        .any(|s| SETTINGS[*s as usize].name == name)
}

/// The settings counted in cells of the grid: on the screen, so many times the level's Cell size.
pub const IN_CELLS: [S; 3] = [S::FINGER_WIDTH, S::POUR_WIDTH, S::SNAP_SWIRL];

/// Feature size, as it was saved until engine 0.54, which did several settings' work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FeatureSize {
    /// "feature", before 0.53.
    Px(f32),
    /// "feature_cells", 0.53.
    Cells(f32),
}

impl FeatureSize {
    /// The one saved, `saved` giving a saved setting by its name.
    pub fn saved(saved: impl Fn(&str) -> Option<f32>) -> Option<FeatureSize> {
        let cells = saved("feature_cells").map(FeatureSize::Cells);
        cells.or_else(|| saved("feature").map(FeatureSize::Px))
    }

    /// Its size in cells of `cell` px, the Cell size it was used with, to the slider's step.
    pub fn cells(self, cell: f32) -> f32 {
        let d = &SETTINGS[S::FINGER_WIDTH as usize];
        let cells = match self {
            FeatureSize::Px(px) => px / cell.max(0.05),
            FeatureSize::Cells(cells) => cells,
        };
        ((cells * 10.0).round() / 10.0).clamp(d.min, d.max)
    }

    /// What it set, into `vals` ([`SETTINGS`]' order, the saved ones in already) at the Cell size
    /// `cell` it was used with, so the liquid stays as it was: Finger width and Pour width as wide,
    /// where `saved` has none of their own, and in a shape (`shape`: not Swipely's dot) the
    /// sparkles as many times their Size.
    pub fn carry(
        self,
        saved: impl Fn(&str) -> Option<f32>,
        cell: f32,
        shape: bool,
        vals: &mut [f32],
    ) {
        for s in [S::FINGER_WIDTH, S::POUR_WIDTH] {
            if saved(SETTINGS[s as usize].name).is_none() {
                vals[s as usize] = self.cells(cell);
            }
        }
        if shape {
            let d = &SETTINGS[S::SPARKLE_SIZE as usize];
            let times = match self {
                FeatureSize::Px(px) => px,
                FeatureSize::Cells(cells) => cells * cell,
            } / crate::pushes::UNIT;
            let size = vals[S::SPARKLE_SIZE as usize] * times;
            vals[S::SPARKLE_SIZE as usize] = ((size * 100.0).round() / 100.0).clamp(d.min, d.max);
        }
    }
}

/// Settings whose slider runs evenly over the value's logarithm (they span decades).
const LOG: [&str; 2] = ["nu", "wave"];

/// Whether setting `name`'s slider runs over its logarithm.
pub fn log_scale(name: &str) -> bool {
    LOG.contains(&name)
}

/// Every setting as JSON: a list of {group, name, label, default, min, max, step, about, log
/// (its slider runs over its logarithm), lab (one of Goo lab's own controls: [`lab_only`])}.
pub fn json() -> String {
    let defaults: Vec<f32> = SETTINGS.iter().map(|s| s.default).collect();
    json_with(&defaults)
}

/// [`json`] with `defaults` (one a setting, in [`SETTINGS`]' order) as each one's default: an
/// app's profile (`profile::values`), so a slider put back goes to the app's own value.
pub fn json_with(defaults: &[f32]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let items: Vec<String> = SETTINGS
        .iter()
        .zip(defaults)
        .map(|(s, d)| {
            format!(
                "{{\"group\":\"{}\",\"name\":\"{}\",\"label\":\"{}\",\"default\":{},\"min\":{},\"max\":{},\"step\":{},\"about\":\"{}\",\"log\":{},\"lab\":{}{}}}",
                esc(s.group),
                esc(s.name),
                esc(s.label),
                d,
                s.min,
                s.max,
                s.step,
                esc(s.about),
                log_scale(s.name),
                lab_only(s.name),
                options(s.name).map_or(String::new(), |o| format!(
                    ",\"options\":[{}]",
                    o.iter().map(|x| format!("\"{}\"", esc(x))).collect::<Vec<_>>().join(",")
                ))
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// Whether setting `i` does anything with the settings `vals`, wherever the liquid runs: what
/// only shows in the lamp's light is hidden while the lamp is off, and a surface pattern's
/// strength, size and rings while there's no pattern.
pub fn shown(i: usize, vals: &[f32]) -> bool {
    if !SETTINGS.get(i).is_some_and(|d| liquid_uses(d.name)) {
        return false;
    }
    let lamp = vals[S::LAMP as usize] > 0.0;
    let pattern = vals[S::SURFACE as usize].round() > 0.0;
    // A bucket past how many there are does nothing.
    let first = S::B1_HUE as usize;
    if (first..first + MOST_BUCKETS * BUCKET_SETTINGS).contains(&i) {
        let n = vals[S::BUCKETS as usize].round() as usize;
        let (k, j) = ((i - first) / BUCKET_SETTINGS, (i - first) % BUCKET_SETTINGS);
        // Its Hue does nothing while its pours take random colours.
        return k < n && !(j == 0 && vals[first + k * BUCKET_SETTINGS + RANDOM] > 0.5);
    }
    match SETTINGS[i].name {
        "lamp_direction" | "lamp_height" | "reflect" | "flake_reflect" | "clear_thin" => lamp,
        "surface_strength" | "surface_size" | "surface_finger" => pattern,
        _ => true,
    }
}
