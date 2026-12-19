//! Source-row rendering: sorts the source list and rebuilds the GTK
//! rows (main thread only).

use std::collections::HashSet;
use std::sync::Arc;

use gtk4::prelude::*;

use super::core::SourceInfo;
use super::{AudioInner, row};

/// Default first, then by name.
pub(super) fn sort_sources(
    sources: &mut [SourceInfo],
    pinned: &HashSet<(bool, String)>,
    output: bool,
) {
    sources.sort_by(|a, b| {
        pinned
            .contains(&(output, b.name.clone()))
            .cmp(&pinned.contains(&(output, a.name.clone())))
            .then_with(|| {
                b.is_default
                    .cmp(&a.is_default)
                    .then_with(|| a.name.cmp(&b.name))
            })
    });
}

/// The row's secondary label: the most significant state.
pub(super) fn detail(src: &SourceInfo) -> String {
    if src.is_default {
        "Default".to_string()
    } else if src.muted {
        "Muted".to_string()
    } else {
        format!("Volume {}%", (src.volume * 100.0).round() as i32)
    }
}

/// Rebuild the source rows (main thread only).
pub(super) fn rebuild_rows(
    list: &gtk4::ListBox,
    sources: &[SourceInfo],
    sinks: &[SourceInfo],
    pinned: &HashSet<(bool, String)>,
    available: bool,
    inner: Arc<AudioInner>,
) {
    let mut child = list.first_child();
    while let Some(c) = child {
        let next = c.next_sibling();
        list.remove(&c);
        child = next;
    }
    if sources.is_empty() && sinks.is_empty() {
        let empty = gtk4::Label::new(Some(if available {
            "No audio devices found"
        } else {
            "Audio is unavailable"
        }));
        empty.add_css_class("dim-label");
        empty.add_css_class("audio-empty");
        empty.set_wrap(true);
        list.append(&empty);
        return;
    }
    for (heading, devices, output) in [("Output", sinks, true), ("Input", sources, false)] {
        let label = gtk4::Label::new(Some(heading));
        label.add_css_class("audio-section");
        label.set_xalign(0.0);
        list.append(&label);
        if devices.is_empty() {
            let empty = gtk4::Label::new(Some(if output {
                "No output devices"
            } else {
                "No input devices"
            }));
            empty.add_css_class("audio-empty");
            empty.set_xalign(0.0);
            list.append(&empty);
            continue;
        }
        let mut sources = devices.to_vec();
        sort_sources(&mut sources, pinned, output);
        for src in &sources {
            list.append(&row::build(
                src,
                output,
                pinned.contains(&(output, src.name.clone())),
                inner.clone(),
            ));
        }
    }
}
