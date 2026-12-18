//! What the desktop says when its window cannot start. A Windows desktop
//! application has no console, so the reason would vanish with stderr
//! (#59): Windows shows it in a task dialog as well.

/// Why the window did not start, as far as the user can act on it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cause {
    /// No OpenGL 2.0 context: a missing or basic graphics driver.
    Graphics,
    /// Windows refused the window or its event loop.
    Window,
    Other,
}

pub(crate) fn cause(error: &eframe::Error) -> Cause {
    match error {
        eframe::Error::OpenGL(_)
        | eframe::Error::Glutin(_)
        | eframe::Error::NoGlutinConfigs(..) => Cause::Graphics,
        eframe::Error::Winit(_) | eframe::Error::WinitEventLoop(_) => Cause::Window,
        _ => Cause::Other,
    }
}

/// The dialog's text: what happened, what to do, and the error itself.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Report {
    pub instruction: &'static str,
    pub content: &'static str,
    pub details: String,
}

pub(crate) fn report(cause: Cause, details: String, arm: bool) -> Report {
    let content = match (cause, arm) {
        (Cause::Graphics, true) => {
            "ArcForge draws its window with OpenGL 2.0 or later, and Windows did not provide it. On Windows on Arm, install the OpenCL, OpenGL, and Vulkan Compatibility Pack from the Microsoft Store, or update the graphics driver from the PC maker. afc, the command-line program, works without it."
        }
        (Cause::Graphics, false) => {
            "ArcForge draws its window with OpenGL 2.0 or later, and Windows did not provide it. Install or update the graphics driver from the PC maker or the graphics card maker; a virtual or remote machine may need its 3D acceleration turned on. afc, the command-line program, works without it."
        }
        (Cause::Window, _) => {
            "Windows could not create the ArcForge window. Try again, and restart Windows if it happens again."
        }
        (Cause::Other, _) => "Try again. If it happens again, report it with the details below.",
    };
    Report {
        instruction: "ArcForge could not start",
        content,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_failures_name_the_driver_and_the_arm_compatibility_pack() {
        let x64 = report(
            Cause::Graphics,
            "egui_glow requires opengl 2.0+".into(),
            false,
        );
        assert_eq!(x64.instruction, "ArcForge could not start");
        assert!(x64.content.contains("OpenGL 2.0"));
        assert!(x64.content.contains("graphics driver"));
        assert!(!x64.content.contains("Compatibility Pack"));
        assert!(
            x64.content
                .contains("afc, the command-line program, works without it")
        );
        assert_eq!(x64.details, "egui_glow requires opengl 2.0+");
        let arm = report(Cause::Graphics, String::new(), true);
        assert!(
            arm.content
                .contains("OpenCL, OpenGL, and Vulkan Compatibility Pack")
        );
    }

    #[test]
    fn other_failures_ask_to_retry_and_keep_the_error() {
        let error = eframe::Error::AppCreation("settings worker".into());
        assert_eq!(cause(&error), Cause::Other);
        let other = report(cause(&error), error.to_string(), false);
        assert!(other.content.starts_with("Try again."));
        assert!(other.details.contains("settings worker"));
        assert!(
            report(Cause::Window, String::new(), false)
                .content
                .contains("could not create the ArcForge window")
        );
    }
}
