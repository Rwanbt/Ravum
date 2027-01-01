//! U2 : l'application de qualification 0 dans une vraie fenêtre, sur la pile
//! modulaire (UI-D21) : winit (fenêtre, entrées), wgpu et Vello (rendu),
//! Parley (texte). `ui-core` garde l'arbre, le layout, le focus, le
//! défilement et la logique ; cette coquille ne fait que traduire les
//! entrées et exécuter les ordres de [`ui_shell::paint`].
//!
//! Démarrage repris du banc (BENCH-U1B-ROUND3, première frame) : le GPU, les
//! pipelines et les polices se préparent dans un thread pendant que la
//! fenêtre se crée ; instance wgpu sur l'API native seule.
//!
//! `UI_SHELL_EXIT_FRAMES=n` : quitte après `n` frames (essai automatique).
//!
//! `UI_SHELL_SKIN=fichier` : habillage rechargé à chaud (U3, L0/L1). Le
//! fichier est relu toutes les 250 ms ; un contenu nouveau passe par
//! [`Shell::reload_skin`] (lecture fail-closed, gate Verify). Un refus ou un
//! fichier illisible laisse l'habillage actif en place et s'affiche sur
//! stderr.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui_core::Event;
use ui_shell::{jit::JitShell, paint, Op, Shell};
use vello::kurbo::{Affine, Rect as KRect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use vello::util::{DeviceHandle, RenderContext, RenderSurface};
use vello::{AaConfig, AaSupport, Renderer, RendererOptions};
use winit::application::ApplicationHandler;
use winit::cursor::{Cursor as WinitCursor, CursorIcon};
use winit::event::{ButtonSource, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId};

const FONT_SIZE: f32 = 13.0;
/// Opération Ravum produite par un clic (`update(state, op, key, value)`).
const POINTER_CLICK: u64 = 1;

struct Warm {
    cx: RenderContext,
    dev_id: usize,
    renderer: Renderer,
    fcx: parley::FontContext,
}

fn render_context() -> RenderContext {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        display: None,
        backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::from_env_or_default(),
    });
    RenderContext {
        instance,
        devices: Vec::new(),
    }
}

fn make_renderer(dev: &DeviceHandle) -> Renderer {
    Renderer::new(
        &dev.device,
        RendererOptions {
            antialiasing_support: AaSupport::area_only(),
            ..RendererOptions::default()
        },
    )
    .expect("renderer")
}

fn warm() -> Warm {
    let fonts = std::thread::spawn(|| {
        let mut fcx = parley::FontContext::new();
        let mut lcx = parley::LayoutContext::<()>::new();
        let mut b = lcx.ranged_builder(&mut fcx, "compteur", 1.0, true);
        b.push_default(parley::StyleProperty::FontSize(FONT_SIZE));
        b.build("compteur").break_all_lines(None);
        fcx
    });
    let mut cx = render_context();
    let dev_id = pollster::block_on(cx.device(None)).expect("no GPU adapter");
    let renderer = make_renderer(&cx.devices[dev_id]);
    Warm {
        cx,
        dev_id,
        renderer,
        fcx: fonts.join().expect("font thread"),
    }
}

/// Moteur de texte partagé entre la mesure (layout de `ui-core`) et le
/// dessin : une seule mise en forme par (texte, échelle).
struct Text {
    fcx: parley::FontContext,
    lcx: parley::LayoutContext<()>,
    /// Mise en forme gardée par texte et échelle (retained) ; vidée si elle
    /// grossit.
    layouts: HashMap<(String, u32), parley::Layout<()>>,
}

impl Text {
    fn layout(&mut self, text: &str, scale: f32) -> &parley::Layout<()> {
        let k = (text.to_string(), scale.to_bits());
        if !self.layouts.contains_key(&k) {
            if self.layouts.len() > 4096 {
                self.layouts.clear();
            }
            let mut b = self.lcx.ranged_builder(&mut self.fcx, text, scale, true);
            b.push_default(parley::StyleProperty::FontSize(FONT_SIZE));
            let mut l = b.build(text);
            l.break_all_lines(None);
            self.layouts.insert(k.clone(), l);
        }
        &self.layouts[&k]
    }
}

struct Gfx {
    window: Arc<dyn Window>,
    surface: RenderSurface<'static>,
    renderer: Renderer,
}

enum ShellMode {
    Rust(Box<Shell>),
    Jit(Box<JitShell>),
}

impl ShellMode {
    /// Curseur du nœud survolé, dans l'arme active.
    fn cursor_at(&self, x: f32, y: f32) -> Option<ui_core::Cursor> {
        match self {
            ShellMode::Rust(shell) => shell.ui.cursor_at(x, y),
            ShellMode::Jit(shell) => shell.ui().cursor_at(x, y),
        }
    }

    fn ui(&self) -> &ui_core::Ui {
        match self {
            Self::Rust(shell) => &shell.ui,
            Self::Jit(shell) => shell.ui(),
        }
    }

    fn ui_mut(&mut self) -> &mut ui_core::Ui {
        match self {
            Self::Rust(shell) => &mut shell.ui,
            Self::Jit(shell) => shell.ui_mut(),
        }
    }

    fn resize(&mut self, viewport: (f32, f32)) {
        match self {
            Self::Rust(shell) => shell.resize(viewport),
            Self::Jit(shell) => shell.ui_mut().resize(viewport),
        }
    }

    /// Intention de pointeur : ce que la fenêtre **veut signaler** à
    /// l'application. Elle traverse d'abord le layout en cours (`hit`), qui est
    /// piloté par l'arbre actif : aucune intention vers un nœud inexistant,
    /// masqué ou hors découpe n'est produite.
    fn event(&mut self, event: &Event) -> bool {
        match self {
            Self::Rust(shell) => shell.event(event),
            Self::Jit(shell) => {
                let before = shell.ui().focus().cloned();
                let mut changed = false;
                shell.ui_mut().dispatch(event);
                // Chaque clic consommé produit une intention de pointeur : la
                // cible doit exister et être peinte dans le layout courant,
                // sinon aucune opération Ravum n'est produite.
                let clicks = shell.ui_mut().take_clicks();
                let intents: Vec<PointerIntent> = clicks
                    .iter()
                    .filter_map(|target| pointer_intent(shell.ui(), target, POINTER_CLICK))
                    .collect();
                for intent in intents {
                    match shell.click(&intent.target) {
                        Ok(true) => changed = true,
                        Ok(false) => {}
                        Err(error) => eprintln!("JIT refusé : {error}"),
                    }
                }
                changed |= shell.ui().focus().cloned() != before;
                changed |= matches!(event, Event::Scroll { .. } | Event::FocusNext);
                changed
            }
        }
    }
}

/// Un clic sur `target` ne devient une intention que si la cible existe et est
/// peinte : un nœud masqué (`style.prop` 15) n'en produit jamais.
fn pointer_intent(ui: &ui_core::Ui, target: &[u64], op: u64) -> Option<PointerIntent> {
    if target.is_empty() || !ui.painted(target) {
        return None;
    }
    let key = *target.last()?;
    Some(PointerIntent {
        target: target.to_vec(),
        key,
        op,
    })
}

/// Intention de pointeur validée par le layout : la cible existe et est
/// peinte, elle est décrite par son chemin et sa clé de nœud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerIntent {
    pub target: Vec<u64>,
    pub key: u64,
    pub op: u64,
}

/// Forme logique → curseur winit. Chaque forme du registre a sa contrepartie ;
/// une forme absente de la plateforme retombe sur la flèche.
fn icon(c: ui_core::Cursor) -> CursorIcon {
    use ui_core::Cursor as C;
    match c {
        C::Default => CursorIcon::Default,
        C::Pointer => CursorIcon::Pointer,
        C::Text => CursorIcon::Text,
        C::Crosshair => CursorIcon::Crosshair,
        C::Move => CursorIcon::Move,
        C::NotAllowed => CursorIcon::NotAllowed,
        C::Wait => CursorIcon::Wait,
        C::Progress => CursorIcon::Progress,
        C::Grab => CursorIcon::Grab,
        C::Grabbing => CursorIcon::Grabbing,
        C::Help => CursorIcon::Help,
        C::ResizeHorizontal => CursorIcon::EwResize,
        C::ResizeVertical => CursorIcon::NsResize,
        C::ResizeNwse => CursorIcon::NwseResize,
        C::ResizeNesw => CursorIcon::NeswResize,
        C::Zoom => CursorIcon::ZoomIn,
    }
}

struct App {
    shell: ShellMode,
    warm: Option<std::thread::JoinHandle<Warm>>,
    cx: Option<RenderContext>,
    text: Option<Rc<RefCell<Text>>>,
    gfx: Option<Gfx>,
    pointer: (f64, f64),
    /// Dernière forme de pointeur demandée : évite un appel système à chaque
    /// mouvement.
    pointer_icon: Option<ui_core::Cursor>,
    frames: u64,
    exit_after: Option<u64>,
    skin: Option<SkinWatch>,
}

/// Surveillance d'un fichier d'habillage par relecture périodique : pas de
/// dépendance de notification, et un éditeur qui remplace le fichier
/// (renommage) est vu comme une simple écriture.
struct SkinWatch {
    path: std::path::PathBuf,
    /// Dernier contenu traité (accepté ou refusé), pour ne pas répéter.
    last: Option<Result<String, String>>,
    next: Instant,
}

const SKIN_POLL: Duration = Duration::from_millis(250);

/// Couleur brute `0xRRGGBBAA` (registre v2) vers une couleur Vello, opacité
/// de la boîte appliquée au canal alpha.
fn rgba(value: u32, opacity: f32) -> Color {
    let alpha = ((value & 0xff) as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
    Color::from_rgba8(
        (value >> 24) as u8,
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        alpha,
    )
}

fn shade(level: usize) -> Color {
    let v = 28 + 8 * (level.min(4) as u8);
    Color::from_rgb8(v, v + 3, v + 8)
}

impl App {
    fn scale(&self) -> f64 {
        self.gfx.as_ref().map_or(1.0, |g| g.window.scale_factor())
    }

    fn draw(&mut self) {
        let s = self.scale();
        let ops = paint(self.shell.ui());
        let engine = self.text.clone().expect("text engine");
        let mut engine = engine.borrow_mut();
        let mut sc = vello::Scene::new();
        let px = |r: &ui_core::Rect| {
            KRect::new(
                r.x as f64 * s,
                r.y as f64 * s,
                (r.x + r.w) as f64 * s,
                (r.y + r.h) as f64 * s,
            )
        };
        for op in &ops {
            match op {
                Op::Fill {
                    rect,
                    level,
                    background,
                    opacity,
                    radius,
                } => {
                    let color = background
                        .map_or_else(|| shade(*level), |background| rgba(background, *opacity));
                    sc.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        color,
                        None,
                        &RoundedRect::from_rect(px(rect), *radius as f64 * s),
                    )
                }
                Op::Shadow {
                    rect,
                    dx,
                    blur,
                    opacity,
                    radius,
                } => {
                    // Ombre noire translucide, décalée. Le flou n'est pas
                    // encore calculé : Vello peint ici un rectangle net.
                    sc.fill(
                        Fill::NonZero,
                        Affine::translate((*dx as f64 * s, *blur as f64 * s)),
                        rgba(0x0000_0060, *opacity),
                        None,
                        &RoundedRect::from_rect(px(rect), *radius as f64 * s),
                    )
                }
                Op::Border {
                    rect,
                    color,
                    width,
                    opacity,
                    radius,
                } => {
                    let color = rgba(*color, *opacity);
                    sc.stroke(
                        &Stroke::new(*width as f64 * s),
                        Affine::IDENTITY,
                        color,
                        None,
                        &RoundedRect::from_rect(
                            px(rect).inset(*width as f64 * s / 2.0),
                            *radius as f64 * s,
                        ),
                    )
                }
                Op::Focus { rect } => sc.stroke(
                    &Stroke::new(2.0 * s),
                    Affine::IDENTITY,
                    Color::from_rgb8(90, 160, 250),
                    None,
                    &RoundedRect::from_rect(px(rect).inset(-s), 4.0 * s),
                ),
                Op::Text {
                    at,
                    clip,
                    text,
                    color,
                    opacity,
                } => {
                    let (x, y) = (at.0 as f64 * s, at.1 as f64 * s);
                    let clip = px(clip);
                    let l = engine.layout(text, s as f32);
                    sc.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &clip);
                    for line in l.lines() {
                        for item in line.items() {
                            if let parley::PositionedLayoutItem::GlyphRun(run) = item {
                                let r = run.run();
                                sc.draw_glyphs(r.font())
                                    .font_size(r.font_size())
                                    .transform(Affine::translate((x, y)))
                                    .brush(match color {
                                        Some(c) => rgba(*c, *opacity),
                                        None => rgba(0xE6E6_E6FF, *opacity),
                                    })
                                    .draw(
                                        Fill::NonZero,
                                        run.positioned_glyphs().map(|g| vello::Glyph {
                                            id: g.id,
                                            x: g.x,
                                            y: g.y,
                                        }),
                                    );
                            }
                        }
                    }
                    sc.pop_layer();
                }
            }
        }
        let cx = self.cx.as_ref().expect("gpu");
        let gfx = self.gfx.as_mut().expect("surface");
        let dev = &cx.devices[gfx.surface.dev_id];
        let (w, h) = (gfx.surface.config.width, gfx.surface.config.height);
        gfx.renderer
            .render_to_texture(
                &dev.device,
                &dev.queue,
                &sc,
                &gfx.surface.target_view,
                &vello::RenderParams {
                    base_color: Color::from_rgb8(20, 22, 26),
                    width: w,
                    height: h,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .expect("render");
        let frame = match gfx.surface.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated => {
                cx.configure_surface(&gfx.surface);
                gfx.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            other => panic!("surface lost: {other:?}"),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = dev
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        gfx.surface
            .blitter
            .copy(&dev.device, &mut enc, &gfx.surface.target_view, &view);
        dev.queue.submit([enc.finish()]);
        dev.queue.present(frame);
        self.frames += 1;
    }

    fn input(&mut self, e: Event) {
        if self.shell.event(&e) {
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
        }
    }
}

impl App {
    fn poll_skin(&mut self) {
        let Some(w) = &mut self.skin else { return };
        let now = Instant::now();
        if now < w.next {
            return;
        }
        w.next = now + SKIN_POLL;
        let read = std::fs::read_to_string(&w.path).map_err(|e| e.to_string());
        if w.last.as_ref() == Some(&read) {
            return;
        }
        w.last = Some(read.clone());
        match read {
            Err(e) => eprintln!("habillage illisible ({e}) : l'actif reste en place"),
            Ok(text) => match &mut self.shell {
                ShellMode::Rust(shell) => match shell.reload_skin(&text) {
                    Ok(level) => {
                        eprintln!("habillage activé : {level:?}");
                        if let Some(g) = &self.gfx {
                            g.window.request_redraw();
                        }
                    }
                    Err(e) => eprintln!("habillage refusé : {e:?} ; l'actif reste en place"),
                },
                ShellMode::Jit(shell) => match shell.reload_source(&text) {
                    Ok(report) => {
                        eprintln!("source JIT activée : {report}");
                        if let Some(g) = &self.gfx {
                            g.window.request_redraw();
                        }
                    }
                    Err(e) => eprintln!("source JIT refusée : {e} ; l'active reste en place"),
                },
            },
        }
    }
}

impl ApplicationHandler for App {
    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        // Pas avant la mesure Parley : le gate jugerait sur la mauvaise.
        if self.text.is_some() {
            self.poll_skin();
        }
        if let Some(w) = &self.skin {
            el.set_control_flow(ControlFlow::WaitUntil(w.next));
        }
    }

    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title(if matches!(self.shell, ShellMode::Jit(_)) {
                "Ravum UI — JIT same-process"
            } else {
                "Ravum UI — application 0"
            })
            .with_surface_size(winit::dpi::LogicalSize::new(1024.0, 700.0));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).expect("window"));
        let size = window.surface_size();
        let Warm {
            cx,
            dev_id,
            renderer,
            fcx,
        } = self
            .warm
            .take()
            .expect("warm-up")
            .join()
            .expect("warm-up thread");
        let cx = self.cx.insert(cx);
        let text = Rc::new(RefCell::new(Text {
            fcx,
            lcx: parley::LayoutContext::new(),
            layouts: HashMap::new(),
        }));
        // From here on, `ui-core` lays text out with Parley's real metrics
        // (in logical pixels) instead of the monospace stand-in.
        let m = text.clone();
        let measured = self.shell.ui_mut().set_measure(Rc::new(move |t: &str| {
            let mut m = m.borrow_mut();
            let l = m.layout(t, 1.0);
            (l.width(), l.height())
        }));
        assert!(measured, "Parley gave an invalid text size");
        self.text = Some(text);
        let surface = pollster::block_on(cx.create_render_surface(
            cx.instance.create_surface(window.clone()).expect("surface"),
            size.width,
            size.height,
            wgpu::PresentMode::AutoVsync,
        ))
        .expect("surface");
        // Fail-closed: a renderer made for a device that cannot present to
        // this window is rebuilt for the one that can.
        let renderer = if surface.dev_id == dev_id {
            renderer
        } else {
            make_renderer(&cx.devices[surface.dev_id])
        };
        let s = window.scale_factor();
        self.shell
            .resize((size.width as f32 / s as f32, size.height as f32 / s as f32));
        window.request_redraw();
        self.gfx = Some(Gfx {
            window,
            surface,
            renderer,
        });
    }

    fn window_event(&mut self, el: &dyn ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::SurfaceResized(size) if size.width > 0 && size.height > 0 => {
                let s = self.scale();
                if let (Some(cx), Some(g)) = (&self.cx, &mut self.gfx) {
                    cx.resize_surface(&mut g.surface, size.width, size.height);
                    g.window.request_redraw();
                }
                self.shell
                    .resize((size.width as f32 / s as f32, size.height as f32 / s as f32));
            }
            WindowEvent::PointerMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                // UI-D33 : la forme du pointeur vient du nœud survolé. Sans
                // curseur déclaré, la fenêtre garde sa flèche — jamais une
                // forme devinée.
                let s = self.scale();
                let wanted = self
                    .shell
                    .cursor_at((position.x / s) as f32, (position.y / s) as f32);
                if wanted != self.pointer_icon {
                    self.pointer_icon = wanted;
                    if let Some(g) = &self.gfx {
                        g.window.set_cursor(WinitCursor::Icon(
                            wanted.map_or(CursorIcon::Default, icon),
                        ));
                    }
                }
            }
            WindowEvent::PointerButton {
                state: ElementState::Pressed,
                position,
                primary: true,
                button: ButtonSource::Mouse(MouseButton::Left) | ButtonSource::Touch { .. },
                ..
            } => {
                let s = self.scale();
                self.pointer = (position.x, position.y);
                self.input(Event::Click {
                    x: (position.x / s) as f32,
                    y: (position.y / s) as f32,
                });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let s = self.scale();
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 48.0,
                    MouseScrollDelta::PixelDelta(p) => (-p.y / s) as f32,
                    // Unknown future units: ignored rather than guessed.
                    _ => return,
                };
                let (x, y) = ((self.pointer.0 / s) as f32, (self.pointer.1 / s) as f32);
                self.input(Event::Scroll { x, y, dy });
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.logical_key == Key::Named(NamedKey::Tab) =>
            {
                self.input(Event::FocusNext);
            }
            WindowEvent::RedrawRequested => {
                self.draw();
                if self.exit_after.is_some_and(|n| self.frames >= n) {
                    el.exit();
                } else if self.exit_after.is_some() {
                    if let Some(g) = &self.gfx {
                        g.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}

fn main() {
    let warm = std::thread::spawn(warm);
    let jit = std::env::args_os().any(|arg| arg == "--jit");
    let source =
        std::env::var("UI_SHELL_SOURCE").unwrap_or_else(|_| ui_shell::jit::DEMO_SOURCE.to_string());
    let shell = if jit {
        match JitShell::new((1024.0, 700.0), &source) {
            Ok(shell) => ShellMode::Jit(Box::new(shell)),
            Err(error) => {
                eprintln!("impossible de démarrer le prototype JIT : {error}");
                std::process::exit(1);
            }
        }
    } else {
        ShellMode::Rust(Box::new(Shell::new((1024.0, 700.0))))
    };
    let app = App {
        shell,
        warm: Some(warm),
        cx: None,
        text: None,
        gfx: None,
        pointer: (0.0, 0.0),
        pointer_icon: None,
        frames: 0,
        exit_after: std::env::var("UI_SHELL_EXIT_FRAMES")
            .ok()
            .and_then(|v| v.parse().ok()),
        skin: std::env::var_os("UI_SHELL_SKIN").map(|p| SkinWatch {
            path: p.into(),
            last: None,
            next: Instant::now(),
        }),
    };
    EventLoop::new()
        .expect("event loop")
        .run_app(app)
        .expect("run");
}
