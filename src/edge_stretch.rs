//! AOSP-style edge stretch on Rune scroll viewports. Keep one handle per viewport,
//! provide it to `EdgeStretchCompositor`, and wrap the scroll element and its content
//! with `EdgeStretch::viewport`. Use distinct nonzero marks for simultaneous viewports.
use rune::{Compositor, El, Frame, Live, ScrollSource, col, effect};
use std::{cell::Cell, collections::HashMap, rc::Rc};
use rune::wgpu::{self, util::DeviceExt};

// Rune's elastic displacement is already damped. Boost the shader input,
// not the scroll offset cancellation, to keep the effect distinct from bounce.
const PULL_GAIN: f32 = 4.0;
// A fling's brief overshoot needs extra gain, but should stay subtler than
// a deliberate pull. The runtime still owns its velocity and spring.
const FLING_GAIN: f32 = 6.0;
const FLING_LIMIT: f32 = 0.18;

#[derive(Clone, Copy, Default)]
struct StretchAxis {
    fling_edge: f32,
}

impl StretchAxis {
    fn sample(&mut self, delta: f32, viewport: f32, source: ScrollSource) -> f32 {
        let edge = if delta == 0.0 { 0.0 } else { delta.signum() };
        if edge == 0.0 || source == ScrollSource::Direct || self.fling_edge != edge {
            self.fling_edge = 0.0;
        }
        if source == ScrollSource::Momentum {
            self.fling_edge = edge;
        }
        if self.fling_edge != 0.0 {
            (-FLING_GAIN * delta / viewport).clamp(-FLING_LIMIT, FLING_LIMIT)
        } else {
            (-PULL_GAIN * delta / viewport).clamp(-1.0, 1.0)
        }
    }
}

#[derive(Clone)]
pub struct EdgeStretch {
    mark: u32,
    pull: Rc<Cell<[f32; 2]>>,
    axes: Rc<Cell<[StretchAxis; 2]>>,
}

impl EdgeStretch {
    pub fn new(mark: u32) -> Self {
        assert_ne!(mark, 0);
        Self {
            mark,
            pull: Default::default(),
            axes: Default::default(),
        }
    }

    /// Sample a custom scroller's damped vertical overshoot in logical points
    /// (negative at the top). Use the same normalization as Rune viewports.
    pub fn sample_vertical_overshoot(&self, delta: f32, height: f32, source: ScrollSource) {
        let mut axes = self.axes.get();
        let pull = if height > 0.0 {
            axes[1].sample(delta, height, source)
        } else {
            axes[1] = StretchAxis::default();
            0.0
        };
        self.axes.set(axes);
        self.pull.set([0.0, pull]);
    }

    /// Attach the effect to a viewport whose owner supplies the pull.
    pub fn custom_viewport(&self, viewport: El) -> El {
        col().w_full().min_h(0.0).grow(1.0).child(viewport).child(
            effect(self.mark)
                .a11y_hidden()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
        )
    }

    /// Place this wrapper in the same flex slot as the viewport. Pass false for
    /// reduced motion. The scroller retains ownership of gestures and rebound.
    pub fn viewport(&self, scroll: El, content: El, enabled: bool) -> El {
        if !enabled {
            self.pull.set([0.0; 2]);
            self.axes.set(Default::default());
            return scroll.child(content);
        }
        let pull = self.pull.clone();
        let axes = self.axes.clone();
        let offset = Live::new([0.0; 2]);
        let content = col().w_full().live_offset(&offset).child(content);
        let scroll = scroll.chain_scroll_offset(move |pos| {
            let mut delta = [0.0; 2];
            let mut norm = [0.0; 2];
            let mut state = axes.get();
            for i in 0..2 {
                if pos.max[i] > 0.0 && pos.viewport[i] > 0.0 {
                    delta[i] = pos.offset[i] - pos.offset[i].clamp(0.0, pos.max[i]);
                    norm[i] = state[i].sample(delta[i], pos.viewport[i], pos.source);
                } else {
                    state[i] = StretchAxis::default();
                }
            }
            axes.set(state);
            // Cancel the ordinary space left by elastic translation before
            // sampling the content texture. Both transforms update without layout.
            offset.set(delta);
            pull.set(norm);
        });
        self.custom_viewport(scroll.child(content))
    }
}

#[test]
fn custom_viewport_uses_rune_normalization() {
    let stretch = EdgeStretch::new(1);
    for (delta, height) in [(-6.0, 600.0), (6.0, 300.0), (0.0, 600.0)] {
        let mut axis = StretchAxis::default();
        for source in [
            ScrollSource::Direct,
            ScrollSource::Momentum,
            ScrollSource::EdgeReturn,
        ] {
            stretch.sample_vertical_overshoot(delta, height, source);
            assert_eq!(
                stretch.pull.get(),
                [0.0, axis.sample(delta, height, source)]
            );
        }
    }
}

type StretchGpu = (
    rune::compose::DeviceKey,
    wgpu::TextureFormat,
    wgpu::RenderPipeline,
    wgpu::Sampler,
    wgpu::Buffer,
);

pub struct EdgeStretchCompositor<S> {
    handles: Vec<fn(&S) -> &EdgeStretch>,
    gpu: HashMap<u32, StretchGpu>,
    active: bool,
}

impl<S> EdgeStretchCompositor<S> {
    pub fn new(handle: fn(&S) -> &EdgeStretch) -> Self {
        Self {
            handles: vec![handle],
            gpu: HashMap::new(),
            active: false,
        }
    }

    /// Register another viewport with its own effect mark.
    pub fn with_viewport(mut self, handle: fn(&S) -> &EdgeStretch) -> Self {
        self.handles.push(handle);
        self
    }
}

impl<S: 'static> Compositor<S> for EdgeStretchCompositor<S> {
    fn release_gpu(&mut self) {
        self.gpu.clear();
    }
    fn draws_own(&self) -> bool {
        self.active
    }
    fn render(&mut self, f: &mut Frame<'_, S>) {
        self.active = false;
        if self
            .handles
            .iter()
            .all(|get| get(&f.rt.state).pull.get() == [0.0; 2])
        {
            f.draw_ui();
            return;
        }
        let pulls: Vec<_> = self
            .handles
            .iter()
            .filter_map(|get| {
                let handle = get(&f.rt.state);
                let pull = handle.pull.get();
                if pull == [0.0; 2] {
                    return None;
                }
                let site = f.effect_slot(handle.mark)?;
                Some((handle.mark, site.index as usize, pull))
            })
            .collect();
        if pulls.is_empty() {
            f.draw_ui();
            return;
        }
        let key = f.device_key();
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        // Request a backdrop copy only for frames with a pull.
        for &(_, index, _) in &pulls {
            f.rt.instances[index].params[0] = 1.0;
        }
        f.ui.prepare(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &f.rt.instances,
            f.size,
        );
        for &(_, index, _) in &pulls {
            f.rt.instances[index].params[0] = 0.0;
        }
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            let Some(&(_, _, pull)) = pulls
                .iter()
                .find(|&&(mark, index, _)| mark == site.mark && index == site.index as usize)
            else {
                return;
            };
            let Some(source) = site.backdrop else {
                return;
            };
            let [x, y, w, h] = site.instance.rect;
            if w < 1.0 || h < 1.0 {
                return;
            }
            if !self
                .gpu
                .get(&site.mark)
                .is_some_and(|g| g.0 == key && g.1 == site.format)
            {
                let module = f.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("AOSP edge stretch"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("edge_stretch.wgsl").into()),
                });
                let pipeline = f
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("AOSP edge stretch"),
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: &module,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        fragment: Some(wgpu::FragmentState {
                            module: &module,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(site.format.into())],
                        }),
                        multiview_mask: None,
                        cache: None,
                    });
                let sampler = f.device.create_sampler(&wgpu::SamplerDescriptor {
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                });
                let uniform = f
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("edge stretch uniforms"),
                        contents: &[0; 32],
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    });
                self.gpu
                    .insert(site.mark, (key, site.format, pipeline, sampler, uniform));
            }
            let (_, _, pipeline, sampler, uniform) = &self.gpu[&site.mark];
            let values = [
                x - site.origin[0],
                y - site.origin[1],
                w,
                h,
                pull[0],
                pull[1],
                0.0,
                0.0,
            ];
            let bytes = values.map(f32::to_ne_bytes);
            f.queue.write_buffer(uniform, 0, bytes.as_flattened());
            let group = f.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("edge stretch source"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
            self.active = true;
        });
    }
}

#[test]
fn stretch_boost_preserves_direction_and_bounds() {
    let mut axis = StretchAxis::default();
    assert_eq!(axis.sample(0.0, 400.0, ScrollSource::Direct), 0.0);
    assert_eq!(axis.sample(-20.0, 400.0, ScrollSource::Direct), 0.2);
    assert_eq!(axis.sample(20.0, 400.0, ScrollSource::Direct), -0.2);
    assert_eq!(axis.sample(-1000.0, 400.0, ScrollSource::Direct), 1.0);
}

#[test]
fn fling_stays_capped_through_edge_return_and_yields_to_touch() {
    let mut axis = StretchAxis::default();
    assert_eq!(
        axis.sample(20.0, 400.0, ScrollSource::Momentum),
        -FLING_LIMIT
    );
    assert_eq!(
        axis.sample(18.0, 400.0, ScrollSource::EdgeReturn),
        -FLING_LIMIT
    );
    assert_eq!(axis.sample(2.0, 400.0, ScrollSource::EdgeReturn), -0.03);
    assert_eq!(axis.sample(20.0, 400.0, ScrollSource::Direct), -0.2);
    assert_eq!(axis.sample(20.0, 400.0, ScrollSource::EdgeReturn), -0.2);
}

#[test]
fn touch_fling_rebounds_at_the_edge() {
    use rune::{Cx, Env, Runtime, ScrollSpec, TouchPhase, el};

    fn view(stretch: &EdgeStretch, _: &mut Cx<EdgeStretch>) -> El {
        stretch.viewport(
            col().w_full().grow(1.0).scroll(ScrollSpec::default()),
            el().h(1000.0),
            true,
        )
    }

    let mut rt = Runtime::new(
        EdgeStretch::new(1),
        view,
        (300.0, 400.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.touch(1, TouchPhase::Started, 150.0, 340.0, 0.0);
    for (i, y) in [300.0, 250.0, 200.0, 150.0, 100.0, 50.0]
        .into_iter()
        .enumerate()
    {
        rt.touch(1, TouchPhase::Moved, 150.0, y, (i + 1) as f64 * 0.016);
        rt.frame(0.016);
    }
    rt.touch(1, TouchPhase::Ended, 150.0, 50.0, 0.1);
    assert_eq!(rt.state.pull.get()[1], 0.0, "release is still in bounds");
    let mut peak = 0.0_f32;
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
        peak = peak.max(-rt.state.pull.get()[1]);
    }
    assert!(
        (0.08..=FLING_LIMIT).contains(&peak),
        "fling should visibly stretch at the bottom edge, got {peak}"
    );
    assert_eq!(rt.state.pull.get()[1], 0.0, "stretch should settle");
}
