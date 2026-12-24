        #[cfg(target_os = "windows")]
        if let Some(editor) = &editor
            && crate::typst_preview::is_typst(editor, cx)
        {
            let workspace = self.workspace.clone();
            let editor = editor.clone();
            return Some(
                IconButton::new("typst-preview", IconName::Eye)
                    .icon_size(IconSize::Small)
                    .style(ButtonStyle::Subtle)
                    .tooltip(Tooltip::text("Preview Typst to the Side (Ctrl+K V)"))
                    .on_click(move |_, window, cx| {
                        if let Some(workspace) = workspace.upgrade() {
                            workspace.update(cx, |workspace, cx| {
                                crate::typst_preview::open(workspace, editor.clone(), window, cx);
                            });
                        }
                    })
                    .into_any_element(),
            );
        }
