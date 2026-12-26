//! See-through: the whole window, or only what lies behind the pictures. The frame carries its own
//! alpha, because Windows can only fade a window as a whole, and the bar must stay in sight.

use crate::app::App;
use crate::chrome::label;
use eframe::egui_wgpu::{self, wgpu};
use egui::{Id, LayerId, Order, Painter, Rect};
use std::sync::Arc;

/// The bar and what is opened from it never fade more than this, so there is always a way back.
pub const FLOOR: f32 = 0.15;
/// How long the bar shows itself when the window comes forward and there is nothing else to see.
const HELLO: f64 = 2.5;

/// What each part of the frame is faded by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fades {
    /// Behind the pictures.
    pub ground: f32,
    /// The board and the media panel, before `all`.
    pub board: f32,
    /// The surface of the bar and the media panel, not what is written on them.
    pub surface: f32,
    /// Everything, at the very end.
    pub all: f32,
}
impl Fades {
    pub fn new(opacity: f32, background_only: bool) -> Self {
        let opacity = opacity.clamp(0.0, 1.0);
        let tools = opacity.max(FLOOR);
        if background_only { Self { ground: opacity, board: 1.0, surface: tools, all: 1.0 } } else { Self { ground: 1.0, board: opacity / tools, surface: 1.0, all: tools } }
    }
}

pub struct SeeThrough {
    /// None where the window can't have an alpha of its own.
    fade: Option<Arc<wgpu::RenderPipeline>>,
    /// The bar shows itself until then.
    pub hello: f64,
}
/// The graphics card and the way to it. Left to itself the library takes Vulkan on some machines, and then the window
/// can't be see-through. A real card comes before one that is only software.
pub fn choose(adapters: &[wgpu::Adapter], surface: Option<&wgpu::Surface<'_>>) -> Result<wgpu::Adapter, String> {
    let fits = adapters.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)));
    fits.min_by_key(|a| rank(a.get_info().backend, a.get_info().device_type)).cloned().ok_or_else(|| "No graphics card can show the window".into())
}
fn rank(backend: wgpu::Backend, kind: wgpu::DeviceType) -> (bool, bool, u8) {
    use wgpu::DeviceType::*;
    let slower = match kind {
        DiscreteGpu => 0,
        IntegratedGpu => 1,
        VirtualGpu => 2,
        _ => 3,
    };
    (kind == Cpu, backend != wgpu::Backend::Dx12, slower)
}

impl SeeThrough {
    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        // on Windows only DX12 can hand over a frame with alpha
        let works = !cfg!(windows) || state.adapter.get_info().backend == wgpu::Backend::Dx12;
        Self { fade: works.then(|| Arc::new(pipeline(state))), hello: HELLO }
    }
    pub fn works(&self) -> bool {
        self.fade.is_some()
    }
    pub fn least(&self) -> f32 {
        if self.works() { 0.0 } else { FLOOR }
    }
}

impl App {
    pub fn fades(&self) -> Fades {
        if self.see.works() { Fades::new(self.prefs.opacity, self.prefs.background_only) } else { Fades::new(1.0, false) }
    }
    /// What Windows itself fades the window by.
    pub fn window_opacity(&self) -> f32 {
        if self.see.works() { 1.0 } else { self.prefs.opacity.max(FLOOR) }
    }
    pub fn opacity_name(&self) -> String {
        if self.prefs.opacity < 0.999 { format!("{} {:.0}%", label::OPACITY_SHORT, self.prefs.opacity * 100.0) } else { label::OPACITY_SHORT.into() }
    }
    /// So little is left of the window that it would be hard to find.
    pub fn faint(&self) -> bool {
        self.prefs.opacity < FLOOR
    }
    pub fn say_hello(&mut self) {
        self.see.hello = self.time() + HELLO;
    }

    /// Fades what has been painted so far inside `rect`.
    pub fn fade(&self, painter: &Painter, rect: Rect, by: f32) {
        if let Some(pipeline) = &self.see.fade
            && by < 0.999
        {
            painter.add(egui_wgpu::Callback::new_paint_callback(rect, Fade { pipeline: pipeline.clone(), by }));
        }
    }
    /// The last thing painted in a frame.
    pub fn fade_all(&self, area: Rect) {
        self.fade(&self.ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("fade all"))), area, self.fades().all);
    }
}

struct Fade {
    pipeline: Arc<wgpu::RenderPipeline>,
    by: f32,
}
impl egui_wgpu::CallbackTrait for Fade {
    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _: &egui_wgpu::CallbackResources) {
        let by = f64::from(self.by);
        pass.set_pipeline(&self.pipeline);
        pass.set_blend_constant(wgpu::Color { r: by, g: by, b: by, a: by });
        pass.draw(0..3, 0..1);
    }
}

/// Paints nothing, and multiplies what is there by the blend constant.
fn pipeline(state: &egui_wgpu::RenderState) -> wgpu::RenderPipeline {
    let shader = state.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("fade"),
        source: wgpu::ShaderSource::Wgsl(
            "@vertex fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
            }
            @fragment fn nothing() -> @location(0) vec4f { return vec4f(0.0); }"
                .into(),
        ),
    });
    let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add };
    state.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("fade"),
        layout: None,
        vertex: wgpu::VertexState { module: &shader, entry_point: None, compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: state.target_format,
                blend: Some(wgpu::BlendState { color: keep, alpha: keep }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dx12_is_chosen_whenever_a_real_card_has_it() {
        use wgpu::{Backend::*, DeviceType::*};
        let best = |all: &[(wgpu::Backend, wgpu::DeviceType)]| all.iter().copied().min_by_key(|a| rank(a.0, a.1)).unwrap();
        assert_eq!(best(&[(Vulkan, DiscreteGpu), (Vulkan, IntegratedGpu), (Dx12, IntegratedGpu), (Dx12, DiscreteGpu), (Dx12, Cpu)]), (Dx12, DiscreteGpu));
        assert_eq!(best(&[(Vulkan, DiscreteGpu), (Dx12, Cpu)]), (Vulkan, DiscreteGpu));
        assert_eq!(best(&[(Vulkan, Cpu), (Dx12, Cpu)]), (Dx12, Cpu));
    }

    #[test]
    fn the_bar_stays_when_all_else_is_gone() {
        let f = Fades::new(0.0, false);
        assert_eq!((f.board, f.all), (0.0, FLOOR));
        let f = Fades::new(0.0, true);
        assert_eq!((f.ground, f.board, f.surface, f.all), (0.0, 1.0, FLOOR, 1.0));
    }

    #[test]
    fn above_the_floor_the_window_fades_as_one() {
        let f = Fades::new(0.6, false);
        assert_eq!((f.ground, f.board, f.all), (1.0, 1.0, 0.6));
    }
}
