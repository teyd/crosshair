//! macOS. None of this needs a permission from the user.
#![allow(unsafe_code)]

use rune_objc::app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use rune_objc::foundation::NSArray;
use rune_objc::{AnyObject, NSString, Retained, autoreleasepool, msg_send};

use super::{Button, Plan, Program, Send};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// Whether a mouse button is held. The first argument says whose events count.
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
}

/// Everything in this login session, for `CGEventSourceButtonState`.
const SESSION: i32 = 0;

pub struct System;

impl System {
    pub fn new(_: Option<Send>) -> Self {
        Self
    }

    #[allow(clippy::unused_self)]
    pub fn prepare(&mut self, _: &Plan) {}

    #[allow(clippy::unused_self)]
    pub fn polls_buttons(&self) -> bool {
        true
    }

    #[allow(clippy::unused_self)]
    pub fn front(&mut self) -> Option<Program> {
        autoreleasepool(|| {
            let workspace = NSWorkspace::shared_workspace();
            // SAFETY: the workspace lives through the call, which returns an app or nil.
            let app = unsafe {
                let app: *mut NSRunningApplication = msg_send![workspace.as_objc_ptr(), frontmostApplication];
                Retained::retain_raw(app)
            };
            program(&*app?, false)
        })
    }

    #[allow(clippy::unused_self)]
    pub fn open(&mut self) -> Vec<Program> {
        autoreleasepool(|| {
            let workspace = NSWorkspace::shared_workspace();
            // SAFETY: the workspace lives through the call, which returns an array of apps.
            let apps = unsafe {
                let apps: *mut NSArray = msg_send![workspace.as_objc_ptr(), runningApplications];
                Retained::retain_raw(apps)
            };
            let Some(apps) = apps else { return Vec::new() };
            let app = |i| {
                let app = apps.object_at_index(i)?;
                // SAFETY: `runningApplications` holds nothing else.
                let app = unsafe { &*std::ptr::from_ref::<AnyObject>(&app).cast::<NSRunningApplication>() };
                // Leaves out helpers without a window.
                if app.activation_policy() == NSApplicationActivationPolicy::Regular {
                    program(app, true)
                } else {
                    None
                }
            };
            (0..apps.count()).filter_map(app).collect()
        })
    }

    #[allow(clippy::unused_self)]
    pub fn pressed(&mut self, button: Button) -> bool {
        let button = match button {
            Button::Right => 1,
            Button::Middle => 2,
            Button::Back => 3,
            Button::Forward => 4,
        };
        // SAFETY: it only reads a state.
        unsafe { CGEventSourceButtonState(SESSION, button) }
    }
}

fn program(app: &NSRunningApplication, open: bool) -> Option<Program> {
    if u32::try_from(app.process_identifier()) == Ok(std::process::id()) {
        return None;
    }
    // SAFETY: the app lives through the call, which returns a string or nil.
    let title = unsafe {
        let name: *const AnyObject = msg_send![app.as_objc_ptr(), localizedName];
        NSString::retain_ptr(name)
    };
    let title = title.map(|t| t.to_string()).unwrap_or_default();
    let id = app.bundle_identifier().map(|id| id.to_string());
    let alias = Some(title.clone()).filter(|t| !t.is_empty());
    let bundle = if open { app.bundle_url() } else { None };
    let icon = bundle.and_then(|url| url.path()).map(|path| path.to_string().into());
    Some(Program { name: id.or_else(|| alias.clone())?, alias, title, icon })
}
