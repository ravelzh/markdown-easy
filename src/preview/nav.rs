//! User-navigation routing: WebKit never leaves the shell page.
//! Which link goes where is decided by `link::classify`.

use webkit6::prelude::*;

use super::LinkCallback;
use crate::link::{Link, classify};

/// Handles user-initiated navigation; everything else (shell load, JS) passes.
pub(super) fn decide_policy(
    decision: &webkit6::PolicyDecision,
    kind: webkit6::PolicyDecisionType,
    on_open_link: &LinkCallback,
) -> bool {
    let Some(uri) = user_navigation_uri(decision, kind) else {
        return false;
    };
    match classify(&uri) {
        Link::External(uri) | Link::OtherFile(uri) => {
            let _ =
                gtk::gio::AppInfo::launch_default_for_uri(&uri, gtk::gio::AppLaunchContext::NONE);
        }
        Link::Document(target) => {
            if let Some(cb) = on_open_link.borrow().as_ref() {
                cb(target);
            }
        }
        Link::Ignore => {}
    }
    decision.ignore();
    true
}

fn user_navigation_uri(
    decision: &webkit6::PolicyDecision,
    kind: webkit6::PolicyDecisionType,
) -> Option<gtk::glib::GString> {
    if kind != webkit6::PolicyDecisionType::NavigationAction {
        return None;
    }
    let nav = decision.downcast_ref::<webkit6::NavigationPolicyDecision>()?;
    let action = nav.navigation_action()?;
    if !action.is_user_gesture() {
        return None;
    }
    action.request()?.uri()
}
