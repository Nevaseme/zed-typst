// SPDX-License-Identifier: GPL-3.0-or-later
use crate::SettingsWindow;
use gpui::{ScrollHandle, prelude::*};
use ui::{Checkbox, ToggleState, prelude::*};

const NATIVE: &str = "native-live";
const OPTIONS: [(&str, &str, &str); 4] = [
    (
        "edit-pdf",
        "Edit PDF",
        "Correct text and numbered equations in a compiled PDF.",
    ),
    (
        "draft",
        "Draft",
        "Replace heavy figures with placeholders in saved previews.",
    ),
    (
        "low-ram",
        "Low RAM",
        "Pause Tinymist and display one rendered page at a time.",
    ),
    (
        NATIVE,
        "Native Live preview",
        "Use Rust and GPUI. Turn off to use WebView2 for text selection and links.",
    ),
];

fn path(name: &str) -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("ZedTypst")
            .join("features")
            .join(format!("{name}.off")),
    )
}

pub fn native_live(flags: &[bool; 4]) -> bool {
    flags[3]
}

pub fn set_native_live(value: bool) -> std::io::Result<()> {
    set_enabled(NATIVE, value)
}

fn set_enabled(name: &str, enabled: bool) -> std::io::Result<()> {
    let file = path(name).ok_or_else(|| std::io::Error::other("Missing LOCALAPPDATA"))?;
    if enabled {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    std::fs::create_dir_all(file.parent().unwrap())?;
    std::fs::write(file, b"")
}

pub fn enabled() -> [bool; 4] {
    OPTIONS.map(|(name, _, _)| !path(name).is_some_and(|p| p.is_file()))
}

pub(crate) fn render(
    _: &SettingsWindow,
    scroll: &ScrollHandle,
    _: &mut Window,
    cx: &mut Context<SettingsWindow>,
) -> AnyElement {
    let flags = enabled();
    v_flex()
        .id("typst-preferences")
        .size_full()
        .pt_2p5()
        .px_8()
        .pb_16()
        .gap_4()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(Label::new("Preview features"))
        .children(
            OPTIONS
                .into_iter()
                .enumerate()
                .map(|(index, (name, title, description))| {
                    let state = if flags[index] {
                        ToggleState::Selected
                    } else {
                        ToggleState::Unselected
                    };
                    v_flex()
                        .gap_1()
                        .child(
                            Checkbox::new(ElementId::from(name), state)
                                .label(title)
                                .on_click(cx.listener(move |_, next: &ToggleState, _, cx| {
                                    if let Err(e) =
                                        set_enabled(name, *next == ToggleState::Selected)
                                    {
                                        eprintln!("Could not save {name}: {e}");
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                }),
        )
        .into_any_element()
}
