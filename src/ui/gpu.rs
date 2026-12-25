#[cfg(not(windows))]
use std::fs;
#[cfg(not(windows))]
use std::path::Path;

#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub has_dri_gpu: bool,
    pub renderer_name: String,
    pub driver_hint: String,
}

/// Probe hardware GPU availability and configure GTK4's hardware-accelerated GSK renderer
/// cleanly BEFORE `gtk4::init` / `Application::run`. Never overrides an explicit user `GSK_RENDERER`.
pub fn detect_and_configure_gpu() -> GpuInfo {
    #[cfg(windows)]
    {
        let chosen = std::env::var("GSK_RENDERER").unwrap_or_else(|_| "auto".to_string());
        return GpuInfo {
            has_dri_gpu: true,
            renderer_name: chosen,
            driver_hint: "Windows GPU".to_string(),
        };
    }

    #[cfg(not(windows))]
    {
        let has_render_node = Path::new("/dev/dri/renderD128").exists();
        let driver_hint = read_drm_driver_hint();
        let user_override = std::env::var("GSK_RENDERER").ok();

        let chosen = if let Some(ov) = user_override {
            ov
        } else if has_render_node && has_vulkan_icd() {
            // Explicit Vulkan gives hardware-accelerated compositing, springs, and zero-copy textures on Vega/Intel/NVIDIA.
            unsafe {
                std::env::set_var("GSK_RENDERER", "vulkan");
            }
            "vulkan".to_string()
        } else if has_render_node {
            unsafe {
                std::env::set_var("GSK_RENDERER", "ngl");
            }
            "ngl".to_string()
        } else {
            "cairo".to_string()
        };

        GpuInfo {
            has_dri_gpu: has_render_node,
            renderer_name: chosen,
            driver_hint,
        }
    }
}

#[cfg(not(windows))]
fn has_vulkan_icd() -> bool {
    for dir in ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"] {
        if let Ok(rd) = fs::read_dir(dir)
            && rd.flatten().any(|e| {
                e.path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|x| x == "json")
            })
        {
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
fn read_drm_driver_hint() -> String {
    for card in ["card0", "card1", "card2"] {
        let uevent = format!("/sys/class/drm/{card}/device/uevent");
        if let Ok(text) = fs::read_to_string(&uevent) {
            for line in text.lines() {
                if let Some(drv) = line.strip_prefix("DRIVER=") {
                    return match drv {
                        "amdgpu" => "AMD GPU".to_string(),
                        "i915" | "xe" => "Intel GPU".to_string(),
                        "nvidia" | "nouveau" => "NVIDIA GPU".to_string(),
                        other => other.to_string(),
                    };
                }
            }
        }
    }
    "Software".to_string()
}

pub fn gpu_badge_label(info: &GpuInfo, turbo: bool) -> String {
    if turbo {
        format!("⚡ Turbo · {}", info.renderer_name.to_uppercase())
    } else if info.has_dri_gpu {
        format!("GPU: {} ({})", info.renderer_name.to_uppercase(), info.driver_hint)
    } else {
        "CPU: Cairo".to_string()
    }
}
