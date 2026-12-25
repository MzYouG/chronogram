use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::AnimationExt;

/// Motion personality & spring helpers tuned per Apple *Designing Fluid Interfaces*
/// + Emil Kowalski's animation rules (critically damped by default, composite-only
/// `opacity` / scroll, interruptible, zero animation in Turbo or Reduced Motion!).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionMode {
    /// Full hardware-accelerated springs & crossfades (Vulkan / NGL GPU)
    FluidGpu,
    /// Low-overhead mode for low-end laptops (instant swaps, minimal press feedback only)
    TurboLowPower,
    /// Accessibility: gentle short opacity fade only, no spatial slides/bounce
    ReducedMotion,
}

pub fn animations_enabled(mode: MotionMode) -> bool {
    if mode == MotionMode::TurboLowPower {
        return false;
    }
    gtk4::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

/// Critically damped Apple-style spring reveal (`damping = 1.0`, zero overshoot)
/// animating GPU-composited `opacity` only (never layout `width`/`height`/`margin`).
pub fn spring_fade_in(widget: &impl IsA<gtk4::Widget>, mode: MotionMode) {
    if mode == MotionMode::TurboLowPower || !animations_enabled(mode) {
        widget.set_opacity(1.0);
        return;
    }
    let w_clone = widget.clone().upcast::<gtk4::Widget>();
    let current = w_clone.opacity().clamp(0.0, 0.99);
    let from = if current < 0.05 || current >= 0.98 { 0.0 } else { current };
    w_clone.set_opacity(from);

    let target = adw::CallbackAnimationTarget::new(move |val| {
        w_clone.set_opacity(val.clamp(0.0, 1.0));
    });
    // Apple critically-damped UI spring: damping ratio 1.0, crisp response ~0.26s
    let damping = if mode == MotionMode::ReducedMotion { 1.0 } else { 1.0 };
    let stiffness = if mode == MotionMode::ReducedMotion { 420.0 } else { 320.0 };
    let params = adw::SpringParams::new(damping, 1.0, stiffness);
    let anim = adw::SpringAnimation::new(widget, from, 1.0, params, target);
    anim.set_epsilon(0.005);
    anim.play();
}

/// Smooth interruptible spring scroll on a `ScrolledWindow` vertical adjustment.
/// Animates scroll offset directly via display-synced GPU frame clock (`add_tick_callback`).
pub fn spring_scroll_to(scroll: &gtk4::ScrolledWindow, target_y: f64, mode: MotionMode) {
    let vadj = scroll.vadjustment();
    let max_y = (vadj.upper() - vadj.page_size()).max(0.0);
    let clamped = target_y.clamp(0.0, max_y);
    if mode != MotionMode::FluidGpu || !animations_enabled(mode) {
        vadj.set_value(clamped);
        return;
    }
    let start = vadj.value();
    if (clamped - start).abs() < 2.0 {
        vadj.set_value(clamped);
        return;
    }
    let vadj_c = vadj.clone();
    let target = adw::CallbackAnimationTarget::new(move |val| {
        vadj_c.set_value(val);
    });
    let params = adw::SpringParams::new(1.0, 1.0, 260.0);
    let anim = adw::SpringAnimation::new(scroll, start, clamped, params, target);
    anim.set_epsilon(0.5);
    anim.play();
}

/// Configure stack transition according to MotionMode (instant on Turbo/keyboard switches!).
pub fn configure_stack_transition(stack: &gtk4::Stack, mode: MotionMode) {
    match mode {
        MotionMode::FluidGpu if animations_enabled(mode) => {
            stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
            stack.set_transition_duration(150);
        }
        MotionMode::ReducedMotion if animations_enabled(mode) => {
            stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
            stack.set_transition_duration(110);
        }
        _ => {
            stack.set_transition_type(gtk4::StackTransitionType::None);
            stack.set_transition_duration(0);
        }
    }
}

/// Critically damped opacity transition for gallery mode/album switches (reads current opacity
/// so rapid clicks stay interruptible with zero jumps; instant in Turbo Low-Power mode).
pub fn spring_view_swap(widget: &impl IsA<gtk4::Widget>, mode: MotionMode) {
    if mode == MotionMode::TurboLowPower || !animations_enabled(mode) {
        widget.set_opacity(1.0);
        return;
    }
    let w_clone = widget.clone().upcast::<gtk4::Widget>();
    let cur = w_clone.opacity();
    let from = if !(0.05..0.95).contains(&cur) { 0.0 } else { cur };
    w_clone.set_opacity(from);
    let target = adw::CallbackAnimationTarget::new(move |val| {
        w_clone.set_opacity(val.clamp(0.0, 1.0));
    });
    let stiffness = if mode == MotionMode::ReducedMotion { 480.0 } else { 360.0 };
    let params = adw::SpringParams::new(1.0, 1.0, stiffness);
    let anim = adw::SpringAnimation::new(widget, from, 1.0, params, target);
    anim.set_epsilon(0.005);
    anim.play();
}
