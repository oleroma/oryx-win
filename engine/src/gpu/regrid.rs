//! The liquid carried by place from the grid it lay on onto the one it lies on now: when its
//! shape changes size, its grid moves over it or its cells change size, the flow, the mass, the
//! pressure, the dyes and the surface stay where they were on the screen (regrid.wgsl). Without
//! it a grid of another size started at rest, all plain water, and one that only reached further
//! stretched the liquid with it.

use super::liquid::uniform_buffer;

/// Where a grid lies: its cells across and down (the walls' ring too), a cell's size and the
/// grid's reach each way of its middle (design units), a design unit's size (px), and whether it
/// is a shape's (else the dot's, whose design unit is its own radius).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub size: [u32; 2],
    pub h: f32,
    pub reach: [f32; 2],
    pub r: f32,
    pub shape: bool,
}

/// How a grid lies on the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Move {
    /// The grid before's cells.
    pub was: [u32; 2],
    /// Its first cell's low corner on the one before, in that one's cells.
    pub at: [f32; 2],
    /// How many of that one's cells a cell is across.
    pub ratio: f32,
    /// A design unit's size before over now.
    pub scale: f32,
    /// Nothing is carried over: the liquid starts at rest.
    pub still: bool,
}

/// The least a grid moves over the one before to be carried, cells.
const LEAST: f32 = 1e-4;

impl Place {
    /// How this grid lies on `was`, its middle `shift` (this one's design units) from that
    /// one's; `None` where it lies just as that one did, or was another kind of shape's.
    fn over(&self, was: &Place, shift: [f32; 2]) -> Option<Move> {
        if self.shape != was.shape {
            return None;
        }
        // A dot's liquid is as big as the dot whatever its radius; a shape's stays its size on
        // the screen.
        let scale = if self.shape {
            was.r / self.r.max(1e-6)
        } else {
            1.0
        };
        let cell = (was.h * scale).max(1e-9);
        let at = [0, 1].map(|k| {
            let low = -(self.reach[k] + self.h) + shift[k];
            (low + (was.reach[k] + was.h) * scale) / cell
        });
        let m = Move {
            was: was.size,
            at,
            ratio: self.h / cell,
            scale,
            still: false,
        };
        let far = self.size[0].max(self.size[1]) as f32;
        let same = self.size == was.size
            && at.iter().all(|a| a.abs() < LEAST)
            && (m.ratio - 1.0).abs() * far < LEAST
            && (scale - 1.0).abs() < LEAST;
        (!same).then_some(m)
    }

    /// How the liquid goes from grid `was` (the last step's) onto this one: starting `fresh`, at
    /// rest; else as this one lies over that one ([`Place::over`]).
    pub fn after(&self, was: Option<Place>, shift: [f32; 2], fresh: bool) -> Option<Move> {
        if fresh {
            return Some(self.still());
        }
        self.over(&was?, shift)
    }

    /// This grid emptied: the liquid on it at rest.
    fn still(&self) -> Move {
        Move {
            was: self.size,
            at: [0.0; 2],
            ratio: 1.0,
            scale: 1.0,
            still: true,
        }
    }
}

/// What is carried, each its own pass.
#[derive(Clone, Copy)]
pub(super) enum Carried {
    Flow,
    Aux,
    Push,
    Height,
    Mass,
}

const GROUP: u32 = 8;
const UNIFORM_BYTES: u64 = 32;

pub(super) struct Regrid {
    /// By [`Carried`].
    passes: [wgpu::ComputePipeline; 5],
    /// The dyes and the water they are in, together ([`Regrid::fields`]).
    fields: wgpu::ComputePipeline,
    uniforms: wgpu::Buffer,
}

impl Regrid {
    pub fn new(device: &wgpu::Device) -> Regrid {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid regrid"),
            source: wgpu::ShaderSource::Wgsl(include_str!("regrid.wgsl").into()),
        });
        let pipeline = |entry: &&str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(*entry),
                layout: None,
                module: &module,
                entry_point: Some(*entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let entries = [
            "cs_flow",
            "cs_aux",
            "cs_push",
            "cs_height",
            "cs_mass",
            "cs_fields",
        ];
        let [flow, aux, push, height, mass, fields] = super::all_of(entries, pipeline);
        Regrid {
            passes: [flow, aux, push, height, mass],
            fields,
            uniforms: uniform_buffer(device, "liquid regrid", UNIFORM_BYTES),
        }
    }

    /// The move the passes recorded next carry by, `poured` fields in use.
    pub fn set(&self, queue: &wgpu::Queue, m: &Move, poured: usize) {
        let floats = [
            m.at[0],
            m.at[1],
            m.ratio,
            if m.still { 1.0 } else { 0.0 },
            m.was[0] as f32,
            m.was[1] as f32,
            m.scale,
            poured as f32,
        ];
        let bytes: Vec<u8> = floats.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.uniforms, 0, &bytes);
    }

    /// `from` (on the grid before, fed `fed`) carried into `to`.
    pub fn carry(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        what: Carried,
        [from, fed, to]: [&wgpu::Texture; 3],
    ) {
        let (read, write) = match what {
            Carried::Flow | Carried::Aux => (1, 3),
            Carried::Push | Carried::Height => (1, 5),
            Carried::Mass => (1, 4),
        };
        let pipeline = &self.passes[what as usize];
        self.pass(
            device,
            encoder,
            pipeline,
            &[(read, from), (2, fed), (write, to)],
        );
    }

    /// The dyes (a layer each) and the water they are in, `from` the grid before (fed `fed`)
    /// `to` this one: a liquid is carried as its share of the water.
    pub fn fields(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        fed: &wgpu::Texture,
        from: [&wgpu::Texture; 2],
        to: [&wgpu::Texture; 2],
    ) {
        let views = [(6, from[0]), (1, from[1]), (2, fed), (7, to[0]), (4, to[1])];
        self.pass(device, encoder, &self.fields, &views);
    }

    /// `pipeline` over the grid the last of `views` (each at its binding) lies on.
    fn pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        views: &[(u32, &wgpu::Texture)],
    ) {
        let Some((_, to)) = views.last() else { return };
        let views: Vec<_> = views
            .iter()
            .map(|(b, t)| (*b, t.create_view(&Default::default())))
            .collect();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: self.uniforms.as_entire_binding(),
        }];
        entries.extend(views.iter().map(|(b, v)| wgpu::BindGroupEntry {
            binding: *b,
            resource: wgpu::BindingResource::TextureView(v),
        }));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid regrid"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("liquid regrid"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(to.width().div_ceil(GROUP), to.height().div_ceil(GROUP), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOT: Place = Place {
        size: [42, 42],
        h: 0.13,
        reach: [2.6, 2.6],
        r: 70.0,
        shape: false,
    };

    #[test]
    fn a_grid_that_lies_as_it_did_is_left_alone() {
        assert_eq!(DOT.over(&DOT, [0.0, 0.0]), None);
        // A dot that swells takes its liquid with it.
        assert_eq!(Place { r: 77.0, ..DOT }.over(&DOT, [0.0, 0.0]), None);
    }

    #[test]
    fn a_wider_shape_keeps_its_liquid_where_it_was_on_the_screen() {
        // Two cells more on the right, a ripple half as big: the first cell lies on the first.
        let was = Place {
            size: [22, 12],
            h: 0.5,
            reach: [5.0, 2.5],
            r: 20.0,
            shape: true,
        };
        let now = Place {
            size: [24, 12],
            h: 1.0,
            reach: [11.0, 5.0],
            r: 10.0,
            shape: true,
        };
        let m = now.over(&was, [1.0, 0.0]).unwrap();
        assert!(m.at[0].abs() < 1e-5 && m.at[1].abs() < 1e-5, "{m:?}");
        assert!((m.ratio - 1.0).abs() < 1e-6 && m.scale == 2.0, "{m:?}");
    }
}
