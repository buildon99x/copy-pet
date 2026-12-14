use super::*;
use crate::{clipboard::ClipStore, i18n::Lang, state::Persist};
use accesskit::{Action, ActionData, Role};

fn pet() -> Pet {
    let mut pet = Pet::new(Persist::default());
    pet.st.set_lang(Lang::En);
    pet.clips = ClipStore::default();
    pet
}
fn named<'a>(tree: &'a TreeUpdate, label: &str) -> (NodeId, &'a Node) {
    tree.nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .map(|(id, node)| (*id, node))
        .unwrap_or_else(|| panic!("missing accessible control: {label}"))
}
fn request(id: NodeId, action: Action) -> ActionRequest {
    ActionRequest {
        target_node: id,
        target_tree: accesskit::TreeId::ROOT,
        action,
        data: None,
    }
}

#[test]
fn companion_controls_have_localized_actions_and_hide_closed_history() {
    let mut pet = pet();
    pet.set_companion_keyboard_controls(true);
    pet.clips.add_copy("private synthetic clip".into(), None);
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (id, node) = named(&tree, "Choose cat");
    assert_eq!(node.role(), Role::Button);
    assert!(node.bounds().unwrap().width() > 0.0);
    assert!(
        model.action(&pet, Surface::Companion, &request(id, Action::Click))
            == Some(Command::OpenGallery)
    );
    named(&tree, "Clipboard");
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|s| s.contains("private synthetic")))
    );
    assert_eq!(model.update(&pet, Surface::Flyout).nodes.len(), 1);
    pet.st.set_lang(Lang::Ko);
    named(&model.update(&pet, Surface::Companion), "고양이 선택");
}

#[test]
fn idle_header_is_transparent_and_local_hover_or_keyboard_reveals_icons() {
    let mut pet = pet();
    pet.st.onboarded = true;
    let (w, h) = pet.canvas_size();
    let render = |pet: &Pet| {
        let mut image = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        pet.render(&mut image);
        image
    };
    let (x, width) = crate::render::COMPANION_BUTTONS[0];
    let cx = (x + width / 2.0) * pet.scale();
    let cy = 21.0 * pet.scale();
    assert!(!pet.companion_controls_visible());
    assert!(pet.companion_action_at(cx, cy).is_none());
    assert_eq!(render(&pet).pixel(cx as u32, cy as u32).unwrap().alpha(), 0);
    pet.set_hover(true);
    pet.set_cursor(cx, cy);
    assert!(pet.companion_controls_visible());
    assert!(pet.companion_action_at(cx, cy).is_some());
    assert!(render(&pet).pixel(cx as u32, cy as u32).unwrap().alpha() > 0);
    pet.set_hover(false);
    pet.clear_cursor();
    pet.set_companion_keyboard_controls(true);
    assert!(pet.companion_controls_visible());
    pet.set_companion_keyboard_controls(false);
    assert!(!pet.companion_controls_visible());
    assert!(pet.companion_action_at(cx, cy).is_none());
}

#[test]
fn first_use_tooltips_match_onboarded_tooltips_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        for (x, width) in crate::render::COMPANION_BUTTONS {
            let mut pet = pet();
            pet.st.set_lang(lang);
            pet.st.onboarded = false;
            pet.set_cursor((x + width / 2.0) * pet.scale(), 21.0 * pet.scale());
            let (w, h) = pet.canvas_size();
            let mut first = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            pet.render(&mut first);
            pet.st.onboarded = true;
            let mut learned = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            pet.render(&mut learned);
            for y in (39.0 * pet.scale()).ceil() as u32..(56.0 * pet.scale()).floor() as u32 {
                for px in 0..w as u32 {
                    assert_eq!(first.pixel(px, y), learned.pixel(px, y),
                        "first-use guidance must not cover either localized icon tooltip");
                }
            }
        }
    }
}

#[test]
fn manager_is_modal_localized_and_preserves_history_and_stale_app_identity() {
    for lang in [Lang::En, Lang::Ko] {
        let mut pet = pet();
        pet.st.set_lang(lang);
        pet.clips
            .add_copy("synthetic hidden history".into(), Some("editor".into()));
        pet.open_panel();
        let mut model = Model::new();
        let history = model.update(&pet, Surface::Companion);
        let (history_row, _) = named(&history, "synthetic hidden history");
        let entry = named(&history, i18n::app_manager(lang, M::Title)).0;
        assert_eq!(
            model.action(&pet, Surface::Companion, &request(entry, Action::Click)),
            Some(Command::OpenAppManager)
        );
        pet.set_app_capture("editor", false);
        pet.open_app_manager();
        let tree = model.update(&pet, Surface::Companion);
        assert!(
            model
                .action(
                    &pet,
                    Surface::Companion,
                    &request(history_row, Action::Click)
                )
                .is_none()
        );
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("synthetic hidden history"))
        );
        let (toggle, action_node) = named(&tree, i18n::source_capture_action(lang, true));
        assert_eq!(action_node.role(), Role::Button);
        assert!(action_node.toggled().is_none(), "an explicit enable command is not the current toggle state");
        let command = model
            .action(&pet, Surface::Companion, &request(toggle, Action::Click))
            .unwrap();
        assert_eq!(
            command,
            Command::AppSetCapture {
                source: "editor".into(),
                enabled: true
            }
        );
        pet.apply_accessibility_command(command);
        assert!(!pet.st.excludes("editor"));
        let tree = model.update(&pet, Surface::Companion);
        let (_, action_node) = named(&tree, i18n::source_capture_action(lang, false));
        assert_eq!(action_node.role(), Role::Button);
        assert!(action_node.toggled().is_none());
        let (_, row) = named(&tree, "editor");
        assert!(row.description().unwrap().contains(i18n::app_manager(lang, M::Collect)));
        let undo = named(&tree, i18n::app_manager(lang, M::Undo)).0;
        pet.apply_accessibility_command(
            model
                .action(&pet, Surface::Companion, &request(undo, Action::Click))
                .unwrap(),
        );
        assert!(pet.st.excludes("editor"));
        assert_eq!(pet.clips.len(), 1);
        pet.apply_accessibility_command(Command::Close);
        assert!(
            model
                .action(&pet, Surface::Companion, &request(toggle, Action::Click))
                .is_none()
        );
        assert_eq!(model.update(&pet, Surface::Flyout).nodes.len(), 1);
    }
}

#[test]
fn manager_unicode_selection_and_mode_instance_changes_revoke_old_editor_requests() {
    let mut pet = pet();
    pet.open_app_manager();
    pet.app_manager_set_query("메모🙂장".into());
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let editor = named(&tree, i18n::app_manager(Lang::En, M::Search)).0;
    assert!(
        model
            .action(&pet, Surface::Companion, &request(editor, Action::Focus))
            .is_some()
    );
    assert!(model.select_all(&pet, Surface::Companion));
    let cleared = model.backspace(&pet, Surface::Companion).unwrap();
    assert_eq!(cleared, Command::SetSearch(String::new()));
    pet.apply_accessibility_command(cleared);
    let command = model
        .text_input(&pet, Surface::Companion, "고양이")
        .unwrap();
    assert_eq!(command, Command::SetSearch("고양이".into()));
    pet.apply_accessibility_command(command);
    assert_eq!(pet.app_manager.as_ref().unwrap().query, "고양이");
    let mut stale = request(editor, Action::SetValue);
    stale.data = Some(ActionData::Value("stale".into()));
    pet.app_manager_action(crate::app_manager::Action::Add);
    assert!(model.action(&pet, Surface::Companion, &stale).is_none());
    pet.apply_accessibility_command(Command::Close);
    pet.open_app_manager();
    assert!(model.action(&pet, Surface::Companion, &stale).is_none());
}

#[test]
fn manager_scroll_and_picker_requests_only_act_on_current_visible_apps() {
    let mut pet = pet();
    for n in 0..18 {
        pet.set_app_capture(&format!("app{n:02}"), false);
    }
    pet.open_app_manager();
    let mut model = Model::new();
    let first = model.update(&pet, Surface::Companion);
    let (row, node) = first
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::ListBoxOption)
        .unwrap();
    let old_row = *row;
    assert!(matches!(
        model.action(&pet, Surface::Companion, &request(old_row, Action::Click)),
        Some(Command::AppSelect(_))
    ));
    let old_toggle = *node.children().first().unwrap();
    let mut scroll = request(NodeId(208), Action::SetValue);
    scroll.data = Some(ActionData::NumericValue(12.0));
    let command = model.action(&pet, Surface::Companion, &scroll).unwrap();
    assert_eq!(command, Command::AppScrollTo { position: 12 });
    pet.apply_accessibility_command(command);
    assert_eq!(pet.app_manager.as_ref().unwrap().scroll, 12);
    assert!(
        model
            .action(
                &pet,
                Surface::Companion,
                &request(old_toggle, Action::Click)
            )
            .is_none()
    );
    pet.apply_accessibility_command(Command::AppPicker);
    let token = pet.take_app_catalog_request().unwrap();
    pet.receive_app_catalog(
        token,
        Ok(vec![crate::app_manager::CaptureApp {
            source: "synthetic.running".into(),
            name: "실행 중인 앱".into(),
        }]),
    );
    let picker = model.update(&pet, Surface::Companion);
    let (row, node) = named(&picker, "실행 중인 앱");
    assert_eq!(
        model.action(&pet, Surface::Companion, &request(row, Action::Click)),
        Some(Command::AppSelect("synthetic.running".into()))
    );
    assert!(!pet.st.excludes("synthetic.running"));
    let add = node.children()[0];
    let command = model
        .action(&pet, Surface::Companion, &request(add, Action::Click))
        .unwrap();
    assert_eq!(command, Command::AppChoose("synthetic.running".into()));
    pet.apply_accessibility_command(command);
    assert!(pet.st.excludes("synthetic.running"));
    assert!(
        model
            .action(&pet, Surface::Companion, &request(add, Action::Click))
            .is_none()
    );
}

#[test]
fn manager_selection_overlay_reuses_one_density_raster_and_tracks_unicode_caret() {
    let mut pet = pet();
    pet.open_app_manager();
    pet.app_manager_set_query("메모장🙂검색".into());
    let mut model = Model::new();
    assert!(model.select_all(&pet, Surface::Companion));
    let (w, h) = pet.canvas_size();
    let mut image = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    model.draw_editor_selection(&pet, Surface::Companion, &mut image, 1.0);
    let builds = model.snapshot_builds;
    let rasters = model.overlay_rasters;
    let (_, Some(overlay)) = model.editor_overlay.as_ref().unwrap() else {
        panic!("manager editor overlay missing");
    };
    let selected = overlay.selected.unwrap();
    assert!(selected.w > 0.0);
    assert!(
        selected.x >= overlay.viewport.x
            && selected.x + selected.w <= overlay.viewport.x + overlay.viewport.w
    );
    assert!(
        overlay.caret.x >= overlay.viewport.x
            && overlay.caret.x + overlay.caret.w <= overlay.viewport.x + overlay.viewport.w
    );
    for _ in 0..8 {
        pet.advance();
        model.draw_editor_selection(&pet, Surface::Companion, &mut image, 1.0);
    }
    assert_eq!(
        (model.snapshot_builds, model.overlay_rasters),
        (builds, rasters)
    );
    assert_eq!(
        model.editor_key(&pet, Surface::Companion, NavKey::Left, false),
        (true, Some(Command::Focus))
    );
    assert_eq!(
        model.text_input(&pet, Surface::Companion, "냥"),
        Some(Command::SetSearch("냥메모장🙂검색".into()))
    );
}

#[test]
fn capture_action_identity_keeps_old_requests_from_reversing_the_policy() {
    for manager in [false, true] {
        let mut pet = pet();
        pet.clips.add_copy("synthetic policy identity".into(), Some("editor".into()));
        let clip = pet.clips.by_index(0).unwrap().id;
        pet.open_panel();
        pet.panel.expanded = Some(clip);
        if manager { pet.open_app_manager(); }
        let mut model = Model::new();
        let old = named(&model.update(&pet, Surface::Companion),
            i18n::source_capture_action(Lang::En, false)).0;
        let command = model.action(&pet, Surface::Companion, &request(old, Action::Click)).unwrap();
        pet.apply_accessibility_command(command);
        assert!(pet.st.excludes("editor"));
        assert!(model.action(&pet, Surface::Companion, &request(old, Action::Click)).is_none(),
            "the old explicit disable action must not become an enable action");
        let current = named(&model.update(&pet, Surface::Companion),
            i18n::source_capture_action(Lang::En, true)).0;
        assert_ne!(old, current);
        // A separate input route can change the policy before this request arrives.
        pet.set_app_capture("editor", true);
        assert!(model.action(&pet, Surface::Companion, &request(current, Action::Click)).is_none());
        assert!(!pet.st.excludes("editor"));
    }
}

#[test]
fn history_capture_action_is_bound_to_the_original_source_even_when_clip_id_survives() {
    let mut pet = pet();
    pet.clips.add_copy("same synthetic content".into(), Some("editor-a".into()));
    let clip = pet.clips.by_index(0).unwrap().id;
    pet.open_panel();
    pet.panel.expanded = Some(clip);
    let mut model = Model::new();
    let old = named(&model.update(&pet, Surface::Companion),
        i18n::source_capture_action(Lang::En, false)).0;
    let saved_command = model.action(&pet, Surface::Companion, &request(old, Action::Click)).unwrap();
    pet.clips.add_copy("same synthetic content".into(), Some("editor-b".into()));
    assert_eq!(pet.clips.by_index(0).unwrap().id, clip);
    assert!(model.action(&pet, Surface::Companion, &request(old, Action::Click)).is_none(),
        "a delayed source action must not follow a surviving clip ID to another app");
    pet.apply_accessibility_command(saved_command);
    assert!(!pet.st.excludes("editor-a") && !pet.st.excludes("editor-b"));
}

#[test]
fn history_capture_actions_require_known_source_and_stale_undo_cannot_target_another_app() {
    let mut pet = pet();
    pet.clips
        .add_copy("synthetic known clip".into(), Some("editor".into()));
    let known = pet.clips.by_index(0).unwrap().id;
    pet.clips.add_copy("synthetic unknown clip".into(), None);
    let unknown = pet.clips.by_index(0).unwrap().id;
    pet.open_panel();
    pet.panel.expanded = Some(known);
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let action = named(&tree, i18n::source_capture_action(Lang::En, false)).0;
    assert_eq!(
        model.action(&pet, Surface::Companion, &request(action, Action::Click)),
        Some(Command::SetSourceCapture(known, "editor".into(), false))
    );
    pet.panel.expanded = Some(unknown);
    let tree = model.update(&pet, Surface::Companion);
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(i18n::source_capture_action(Lang::En, false)))
    );
    assert!(
        model
            .action(&pet, Surface::Companion, &request(action, Action::Click))
            .is_none()
    );
    pet.set_app_capture("editor", false);
    let old = named(
        &model.update(&pet, Surface::Companion),
        i18n::app_manager(Lang::En, M::Undo),
    )
    .0;
    pet.set_app_capture("browser", false);
    assert!(
        model
            .action(&pet, Surface::Companion, &request(old, Action::Click))
            .is_none()
    );
    let current = named(
        &model.update(&pet, Surface::Companion),
        i18n::app_manager(Lang::En, M::Undo),
    )
    .0;
    assert_ne!(current, old);
    let command = model
        .action(&pet, Surface::Companion, &request(current, Action::Click))
        .unwrap();
    pet.apply_accessibility_command(command);
    assert!(!pet.st.excludes("browser"));
    assert!(pet.st.excludes("editor"));
    assert_eq!(pet.clips.len(), 2);
}

#[test]
fn picker_app_ids_remain_stable_while_live_and_are_never_reused_after_catalog_removal() {
    let mut pet = pet();
    pet.open_app_manager();
    pet.apply_accessibility_command(Command::AppPicker);
    let token = pet.take_app_catalog_request().unwrap();
    let app = crate::app_manager::CaptureApp {
        source: "synthetic.editor".into(),
        name: "Synthetic Editor".into(),
    };
    pet.receive_app_catalog(token, Ok(vec![app.clone()]));
    let mut model = Model::new();
    let id = named(&model.update(&pet, Surface::Companion), "Synthetic Editor").0;
    assert_eq!(
        named(&model.update(&pet, Surface::Companion), "Synthetic Editor").0,
        id
    );
    pet.apply_accessibility_command(Command::AppRefresh);
    let token = pet.take_app_catalog_request().unwrap();
    pet.receive_app_catalog(token, Ok(Vec::new()));
    assert!(
        model
            .action(&pet, Surface::Companion, &request(id, Action::Click))
            .is_none()
    );
    assert!(model.app_ids.is_empty());
    pet.apply_accessibility_command(Command::AppRefresh);
    let token = pet.take_app_catalog_request().unwrap();
    pet.receive_app_catalog(token, Ok(vec![app]));
    let replacement = named(&model.update(&pet, Surface::Companion), "Synthetic Editor").0;
    assert_ne!(id, replacement);
    assert_eq!(model.app_ids.len(), 2);
}

#[test]
fn hidden_companion_icons_reject_stale_actions_until_explicit_focus_reveals_them() {
    let mut pet = pet();
    let mut model = Model::new();
    let idle = model.update(&pet, Surface::Companion);
    assert!(
        !idle
            .nodes
            .iter()
            .any(|(id, _)| [NodeId(2), NodeId(3)].contains(id))
    );
    assert!(
        model
            .action(&pet, Surface::Companion, &request(NodeId(2), Action::Click))
            .is_none()
    );
    assert_eq!(
        model.action(&pet, Surface::Companion, &request(ROOT, Action::Focus)),
        Some(Command::Focus)
    );
    pet.set_companion_keyboard_controls(true);
    let visible = model.update(&pet, Surface::Companion);
    let (id, node) = named(&visible, "Choose cat");
    let (x, w) = crate::render::COMPANION_BUTTONS[0];
    assert_eq!(
        node.bounds(),
        Some(bounds(
            x * pet.scale(),
            6.0 * pet.scale(),
            w * pet.scale(),
            30.0 * pet.scale()
        ))
    );
    assert_eq!(
        model.action(&pet, Surface::Companion, &request(id, Action::Click)),
        Some(Command::OpenGallery)
    );
    pet.set_companion_keyboard_controls(false);
    assert!(
        model
            .action(&pet, Surface::Companion, &request(id, Action::Click))
            .is_none()
    );
    model.update(&pet, Surface::Companion);
    assert!(model.update_if_changed(&pet, Surface::Companion).is_none());
    pet.advance();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_none());
}

#[test]
fn history_row_ids_survive_reordering_and_reject_deleted_or_filtered_actions() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic first".into(), None);
    pet.clips.add_copy("synthetic second".into(), None);
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (node_id, _) = named(&tree, "synthetic first");
    let clip_id = pet.clips.visible("first")[0].id;
    assert!(
        model.action(&pet, Surface::Companion, &request(node_id, Action::Click))
            == Some(Command::SelectClip(clip_id))
    );
    let row = tree.nodes.iter().find(|(id, _)| *id == node_id).unwrap();
    let copy = row
        .1
        .children()
        .iter()
        .find(|id| {
            tree.nodes
                .iter()
                .any(|(key, node)| key == *id && node.label() == Some("Copy clip"))
        })
        .unwrap();
    assert!(
        model.action(&pet, Surface::Companion, &request(*copy, Action::Click))
            == Some(Command::Copy(clip_id))
    );
    pet.clips.toggle_pin(clip_id);
    assert_eq!(
        named(&model.update(&pet, Surface::Companion), "synthetic first").0,
        node_id
    );
    pet.panel.query = "second".into();
    assert!(
        model
            .action(&pet, Surface::Companion, &request(node_id, Action::Click))
            .is_none()
    );
    pet.panel.query.clear();
    pet.clips.delete(clip_id);
    assert!(
        model
            .action(&pet, Surface::Companion, &request(node_id, Action::Click))
            .is_none()
    );
}

#[test]
fn gallery_exposes_twelve_choices_modes_and_apply_without_history() {
    let mut pet = pet();
    pet.clips.add_copy("hidden synthetic text".into(), None);
    pet.open_cat_picker();
    let tree = Model::new().update(&pet, Surface::Companion);
    assert_eq!(
        tree.nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::RadioButton)
            .count(),
        16
    );
    for kind in CatKind::ALL {
        named(&tree, kind.name(Lang::En));
    }
    named(&tree, "Choose this cat");
    named(&tree, "Close");
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|s| s.contains("hidden synthetic")))
    );
}

#[test]
fn history_announcements_are_bounded_quiet_and_only_include_rendered_rows() {
    let mut pet = pet();
    for i in 0..30 {
        pet.clips
            .add_copy(format!("synthetic {i} {}", "가".repeat(500)), None);
    }
    pet.open_panel();
    let tree = Model::new().update(&pet, Surface::Companion);
    let rows: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListBoxOption)
        .collect();
    assert_eq!(rows.len(), pet.panel.active_layout().rows);
    assert!(
        rows.iter()
            .all(|(_, n)| n.label().unwrap().chars().count() <= 241)
    );
    assert!(tree.nodes.iter().all(|(_, n)| n.live().is_none()));
    let labels = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.label())
        .collect::<Vec<_>>()
        .join("|");
    assert!(!labels.contains("synthetic 0 "));
    pet.open_flyout();
    assert!(
        Model::new()
            .update(&pet, Surface::Companion)
            .nodes
            .iter()
            .all(|(_, n)| n.role() != Role::ListBoxOption)
    );
    assert!(
        Model::new()
            .update(&pet, Surface::Flyout)
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::ListBoxOption)
    );
}

#[test]
fn search_value_action_targets_only_the_visible_editor() {
    let mut pet = pet();
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (id, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::SearchInput)
        .unwrap();
    assert_eq!(node.value(), Some(""));
    let mut req = request(*id, Action::SetValue);
    req.data = Some(ActionData::Value("고양이 synthetic".into()));
    assert!(
        model.action(&pet, Surface::Companion, &req)
            == Some(Command::SetSearch("고양이 synthetic".into()))
    );
    pet.toggle_panel();
    assert!(model.action(&pet, Surface::Companion, &req).is_none());
}

#[test]
fn history_has_no_retired_queue_actions_or_footer_buttons_in_either_language() {
    for lang in [Lang::En, Lang::Ko] {
        let mut pet = pet();
        pet.st.set_lang(lang);
        pet.clips
            .add_copy("synthetic current history clip".into(), None);
        for surface in [Surface::Companion, Surface::Flyout] {
            match surface {
                Surface::Companion => pet.open_panel(),
                Surface::Flyout => pet.open_flyout(),
            }
            let mut model = Model::new();
            let tree = model.update(&pet, surface);
            let layout = pet.panel.active_layout();
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.role() == Role::SearchInput)
            );
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.role() == Role::ListBoxOption)
            );
            assert!(
                tree.nodes
                    .iter()
                    .filter(|(_, node)| node
                        .bounds()
                        .is_some_and(|bounds| bounds.y0 >= layout.footer_y as f64))
                    .filter(|(_, node)| node.supports_action(Action::Click))
                    .all(|(id, _)| *id == NodeId(200)),
                "the history footer exposes only the intentional app-management entry"
            );
            for text in tree
                .nodes
                .iter()
                .flat_map(|(_, node)| [node.label(), node.value(), node.description()])
                .flatten()
            {
                assert!(
                    !["Queue", "대기열", "Add/remove", "추가/제거"]
                        .iter()
                        .any(|retired| text.contains(retired))
                );
            }
            for old_id in 70..=78 {
                assert!(
                    model
                        .action(&pet, surface, &request(NodeId(old_id), Action::Click))
                        .is_none()
                );
            }
            let mut old_scroll = request(NodeId(64), Action::SetValue);
            old_scroll.data = Some(ActionData::NumericValue(1.0));
            assert!(model.action(&pet, surface, &old_scroll).is_none());
            let (w, h) = if surface == Surface::Flyout {
                pet.flyout_size()
            } else {
                pet.canvas_size()
            };
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            if surface == Surface::Flyout {
                pet.render_flyout(&mut pm);
            } else {
                pet.render(&mut pm);
            }
            let pixel = pm
                .pixel(
                    (pet.panel.app_manager_bounds().x + pet.panel.app_manager_bounds().w - 2.0)
                        as u32,
                    (layout.footer_y + 7.0) as u32,
                )
                .unwrap();
            assert_eq!(
                (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
                (237, 228, 212, 255),
                "the compact app-management entry replaces retired controls"
            );
        }
    }
}

#[test]
fn row_actions_match_visible_expansion_and_image_capabilities() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic row actions".into(), None);
    let id = pet.clips.by_index(0).unwrap().id;
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (more, _) = named(&tree, "More actions");
    assert!(
        model.action(&pet, Surface::Companion, &request(more, Action::Click))
            == Some(Command::More(id))
    );
    pet.panel.expanded = Some(id);
    let tree = model.update(&pet, Surface::Companion);
    for label in ["Paste as plain text", "Edit tags", "Delete clip"] {
        named(&tree, label);
    }
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("More actions"))
    );
    assert!(
        model
            .action(&pet, Surface::Companion, &request(more, Action::Click))
            .is_none()
    );
    pet.panel.tag_edit = Some((id, "synthetic, 태그".into()));
    let tree = model.update(&pet, Surface::Companion);
    let (_, editor) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::TextInput)
        .unwrap();
    assert_eq!(editor.value(), Some("synthetic, 태그"));
}

#[test]
fn editor_selection_replaces_unicode_range_and_rejects_foreign_text_nodes() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.query = "가나🙂다".into();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (id, node) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::SearchInput)
        .unwrap();
    let run = node.children()[0];
    let mut select = request(*id, Action::SetTextSelection);
    select.data = Some(ActionData::SetTextSelection(accesskit::TextSelection {
        anchor: accesskit::TextPosition {
            node: run,
            character_index: 1,
        },
        focus: accesskit::TextPosition {
            node: run,
            character_index: 3,
        },
    }));
    assert!(model.action(&pet, Surface::Companion, &select).is_some());
    assert!(
        model.text_input(&pet, Surface::Companion, "냥")
            == Some(Command::SetSearch("가냥다".into()))
    );
    let Some(ActionData::SetTextSelection(ref mut range)) = select.data else {
        unreachable!()
    };
    range.anchor.node = ROOT;
    assert!(model.action(&pet, Surface::Companion, &select).is_none());
}

#[test]
fn focus_navigation_does_not_mutate_normal_source_filter() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.source = Some("synthetic source".into());
    let mut model = Model::new();
    assert!(!model.has_focus());
    assert!(model.move_focus(&pet, Surface::Companion, false).is_some());
    assert!(model.has_focus());
    assert!(model.focused_bounds(&pet, Surface::Companion).is_some());
    assert_eq!(pet.panel.source.as_deref(), Some("synthetic source"));
    model.clear_focus();
    assert!(!model.has_focus());
}

#[test]
fn deleted_row_identity_storage_stays_bounded_during_long_sessions() {
    let mut pet = pet();
    pet.open_panel();
    let mut model = Model::new();
    for i in 0..260 {
        pet.clips.add_copy(format!("synthetic churn {i}"), None);
        model.update(&pet, Surface::Companion);
    }
    assert!(
        model.ids.len() <= pet.clips.len() * 6,
        "dead clip keys must not accumulate forever"
    );
    pet.clips.clear_unpinned();
    model.update(&pet, Surface::Companion);
    assert!(model.ids.is_empty());
}

#[test]
fn image_row_never_exposes_paste_plain_and_its_ocr_text_stays_private() {
    let mut pet = pet();
    let image =
        crate::clip_image::ClipImage::from_pixmap(&tiny_skia::Pixmap::new(2, 3).unwrap()).unwrap();
    pet.clips.add_image(image, None);
    let clip = pet.clips.by_index(0).unwrap();
    let id = clip.id;
    let generation = clip.image_generation;
    let image = clip.image.clone().unwrap();
    pet.clips.set_ocr_text(
        id,
        generation,
        &image,
        "synthetic recognized private text".into(),
    );
    pet.open_panel();
    pet.panel.expanded = Some(id);
    let tree = Model::new().update(&pet, Surface::Companion);
    named(&tree, "Image 2 × 3");
    named(&tree, "Copy clip");
    named(&tree, "Delete clip");
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Paste as plain text"))
    );
    assert!(!tree.nodes.iter().any(|(_, node)| {
        node.label()
            .is_some_and(|label| label.contains("recognized private"))
            || node
                .value()
                .is_some_and(|value| value.contains("recognized private"))
    }));
}

#[test]
fn manually_requested_status_is_discoverable_without_clipboard_live_announcements() {
    let mut pet = pet();
    pet.clips
        .add_copy("synthetic private copied content".into(), None);
    pet.set_toast("synthetic preparation complete".into(), 3.0);
    let tree = Model::new().update(&pet, Surface::Companion);
    let (_, node) = named(&tree, "synthetic preparation complete");
    assert_eq!(node.role(), Role::Status);
    assert_eq!(node.live(), Some(accesskit::Live::Polite));
    assert!(!tree.nodes.iter().any(|(_, node)| {
        node.label()
            .is_some_and(|label| label.contains("private copied"))
    }));
}

#[test]
fn tag_editor_requests_for_previous_clip_cannot_edit_new_clip() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic A".into(), None);
    let a = pet.clips.by_index(0).unwrap().id;
    pet.clips.add_copy("synthetic B".into(), None);
    let b = pet.clips.by_index(0).unwrap().id;
    pet.open_panel();
    pet.panel.tag_edit = Some((a, "first".into()));
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (editor, node) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput)
        .unwrap();
    let mut value = request(*editor, Action::SetValue);
    value.data = Some(ActionData::Value("stale draft".into()));
    let mut select = request(*editor, Action::SetTextSelection);
    let run = node.children()[0];
    select.data = Some(ActionData::SetTextSelection(accesskit::TextSelection {
        anchor: accesskit::TextPosition {
            node: run,
            character_index: 0,
        },
        focus: accesskit::TextPosition {
            node: run,
            character_index: 1,
        },
    }));
    pet.panel.tag_edit = Some((b, "second".into()));
    assert!(model.action(&pet, Surface::Companion, &value).is_none());
    assert!(model.action(&pet, Surface::Companion, &select).is_none());
    assert_eq!(pet.panel.tag_edit.as_ref().unwrap().1, "second");
}

#[test]
fn editor_delete_and_caret_keys_only_edit_the_focused_unicode_text() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic retained row".into(), None);
    pet.open_panel();
    pet.panel.query = "가나🙂다".into();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let id = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::SearchInput)
        .unwrap()
        .0;
    model.action(&pet, Surface::Companion, &request(id, Action::Focus));
    assert!(
        model
            .editor_key(&pet, Surface::Companion, NavKey::Home, false)
            .0
    );
    assert!(
        model
            .editor_key(&pet, Surface::Companion, NavKey::Right, false)
            .0
    );
    let (handled, command) = model.editor_key(&pet, Surface::Companion, NavKey::Delete, false);
    assert!(handled);
    assert!(command == Some(Command::SetSearch("가🙂다".into())));
    assert_eq!(
        pet.clips.len(),
        1,
        "editing never dispatches a history Delete"
    );
    pet.panel.query = "가나🙂다".into();
    model.select_all(&pet, Surface::Companion);
    assert!(
        model.text_input(&pet, Surface::Companion, "붙여넣기")
            == Some(Command::SetSearch("붙여넣기".into()))
    );
}

#[test]
fn unchanged_animation_does_not_rebuild_tree_but_visible_semantic_changes_do() {
    let mut pet = pet();
    let mut model = Model::new();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
    pet.advance();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_none());
    pet.open_panel();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
    assert!(model.update_if_changed(&pet, Surface::Companion).is_none());
    model.move_focus(&pet, Surface::Companion, false);
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
    pet.panel.query = "synthetic query".into();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
    pet.set_toast("synthetic status".into(), 3.0);
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
    assert_eq!(
        model.update(&pet, Surface::Flyout).nodes.len(),
        1,
        "an unowned flyout exposes no companion status"
    );
    model.invalidate();
    assert!(model.update_if_changed(&pet, Surface::Companion).is_some());
}

#[test]
fn scrollable_history_owns_its_rows_and_offers_page_navigation() {
    let mut pet = pet();
    for i in 0..20 {
        pet.clips.add_copy(format!("synthetic scrolling {i}"), None);
    }
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (list, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::ListBox)
        .unwrap();
    assert!(node.scroll_y_max().unwrap() > 0.0);
    let command = model.action(
        &pet,
        Surface::Companion,
        &request(*list, Action::ScrollDown),
    );
    assert!(command == Some(Command::Navigation(NavKey::PageDown)));
    pet.apply_accessibility_command(command.unwrap());
    let next = model.update(&pet, Surface::Companion);
    assert_ne!(
        tree.nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ListBoxOption)
            .unwrap()
            .0,
        next.nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ListBoxOption)
            .unwrap()
            .0
    );
    let (_, list) = next
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::ListBox)
        .unwrap();
    for (id, _) in next
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::ListBoxOption)
    {
        assert!(list.children().contains(id));
    }
}

#[test]
fn oversized_foreign_value_requests_are_bounded_before_channel_retention() {
    let mut req = request(NodeId(40), Action::SetValue);
    req.data = Some(ActionData::Value("가".repeat(100_000).into()));
    let req = bound_action_request(req).unwrap();
    let Some(ActionData::Value(value)) = req.data else {
        unreachable!()
    };
    assert_eq!(value.chars().count(), 256);
    assert_eq!(value.len(), 768);
    assert_eq!(
        summary(&format!("{}unscanned synthetic content", " ".repeat(5000))),
        "…"
    );
}

#[test]
fn hidden_companion_revokes_existing_panel_copy_and_editor_actions() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic visible clip".into(), None);
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let copy = named(&tree, "Copy clip").0;
    let search = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::SearchInput)
        .unwrap()
        .0;
    let mut value = request(search, Action::SetValue);
    value.data = Some(ActionData::Value("stale hidden draft".into()));
    pet.st.window_level = 2;
    assert_eq!(model.update(&pet, Surface::Companion).nodes.len(), 1);
    assert!(
        model
            .action(&pet, Surface::Companion, &request(copy, Action::Click))
            .is_none()
    );
    assert!(model.action(&pet, Surface::Companion, &value).is_none());
}

#[test]
fn keyboard_mode_reconciles_new_search_focus_and_resets_after_surface_closes() {
    let mut pet = pet();
    pet.set_companion_keyboard_controls(true);
    let mut model = Model::new();
    model.update(&pet, Surface::Companion);
    model.move_focus(&pet, Surface::Companion, false);
    model.move_focus(&pet, Surface::Companion, false);
    let command = model.activate(&pet, Surface::Companion).unwrap();
    assert_eq!(command, Command::OpenHistory);
    pet.apply_accessibility_command(command);
    model.sync_focus(&pet, Surface::Companion);
    assert!(model.editor_focused(&pet, Surface::Companion));
    assert!(
        model.update_if_changed(&pet, Surface::Companion).is_some(),
        "keyboard reconciliation must preserve the pending platform update"
    );
    assert_eq!(
        model.text_input(&pet, Surface::Companion, "synthetic keyboard query"),
        Some(Command::SetSearch("synthetic keyboard query".into()))
    );
    pet.apply_accessibility_command(Command::Close);
    model.sync_focus(&pet, Surface::Companion);
    assert!(!model.has_focus());
    pet.open_panel();
    model.update_if_changed(&pet, Surface::Companion);
    assert!(!model.has_focus());
}

#[test]
fn history_scrollbar_exposes_numeric_range_to_reach_rows_beyond_the_viewport() {
    let mut pet = pet();
    for i in 0..20 {
        pet.clips.add_copy(format!("synthetic range {i}"), None);
    }
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (id, node) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Slider)
        .unwrap();
    assert_eq!(node.min_numeric_value(), Some(0.0));
    assert_eq!(node.max_numeric_value(), Some(15.0));
    let id = *id;
    assert_eq!(
        model.action(&pet, Surface::Companion, &request(id, Action::Focus)),
        Some(Command::Focus)
    );
    assert_eq!(
        model.scroll_key(&pet, Surface::Companion, NavKey::PageDown),
        (true, Some(Command::ScrollTo { position: 5 }))
    );
    let mut req = request(id, Action::SetValue);
    req.data = Some(ActionData::NumericValue(10.0));
    let command = model.action(&pet, Surface::Companion, &req).unwrap();
    assert_eq!(command, Command::ScrollTo { position: 10 });
    pet.apply_accessibility_command(command);
    assert_eq!(pet.panel.scroll, 10);
    let next = model.update(&pet, Surface::Companion);
    assert_eq!(
        next.nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Slider)
            .unwrap()
            .1
            .numeric_value(),
        Some(10.0)
    );
    req.data = Some(ActionData::NumericValue(f64::NAN));
    assert!(bound_action_request(req.clone()).is_none());
    assert!(model.action(&pet, Surface::Companion, &req).is_none());
    req.data = Some(ActionData::NumericValue(1e100));
    assert_eq!(
        model.action(&pet, Surface::Companion, &req),
        Some(Command::ScrollTo { position: 15 })
    );
}

#[test]
fn animated_paints_reuse_focus_bounds_until_visible_geometry_changes() {
    let mut pet = pet();
    pet.set_companion_keyboard_controls(true);
    let mut model = Model::new();
    model.move_focus(&pet, Surface::Companion, false);
    let initial = model.focused_bounds(&pet, Surface::Companion).unwrap();
    let builds = model.snapshot_builds;
    for _ in 0..12 {
        pet.advance();
        assert_eq!(
            model.focused_bounds(&pet, Surface::Companion),
            Some(initial)
        );
    }
    assert_eq!(
        model.snapshot_builds, builds,
        "painting unchanged focus must not rebuild semantic trees"
    );
    pet.set_scale_idx(2);
    let resized = model.focused_bounds(&pet, Surface::Companion).unwrap();
    assert!(resized.width() > initial.width());
    let builds = model.snapshot_builds;
    for _ in 0..12 {
        model.focused_bounds(&pet, Surface::Companion);
    }
    assert_eq!(model.snapshot_builds, builds);
    assert!(
        model.update_if_changed(&pet, Surface::Companion).is_some(),
        "focus-bound caching must preserve unpublished tree changes"
    );
    let builds = model.snapshot_builds;
    assert_eq!(
        model.focused_bounds(&pet, Surface::Companion),
        Some(resized)
    );
    assert_eq!(
        model.snapshot_builds, builds,
        "publishing a fresh tree must prime the paint bounds cache"
    );
}

#[test]
fn pointer_moves_active_row_focus_to_search_without_activating_other_controls() {
    let mut pet = pet();
    pet.clips.add_copy("synthetic pointer row".into(), None);
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let row = named(&tree, "synthetic pointer row").0;
    model.action(&pet, Surface::Companion, &request(row, Action::Focus));
    let search = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::SearchInput)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    model.pointer_focus(
        &pet,
        Surface::Companion,
        (search.x0 + search.x1) / 2.0,
        (search.y0 + search.y1) / 2.0,
    );
    assert_eq!(
        model.text_input(&pet, Surface::Companion, "synthetic typed"),
        Some(Command::SetSearch("synthetic typed".into()))
    );
    pet.panel.clear_armed = true;
    let clear = named(&tree, "Clear history").1.bounds().unwrap();
    model.pointer_focus(
        &pet,
        Surface::Companion,
        (clear.x0 + clear.x1) / 2.0,
        (clear.y0 + clear.y1) / 2.0,
    );
    assert!(
        pet.panel.clear_armed,
        "focus tracking must not execute a Pet command"
    );
    assert_eq!(
        model.activate(&pet, Surface::Companion),
        Some(Command::ClearHistory)
    );
    let pin = named(&tree, "Pin (Ctrl/Cmd+P)").1.bounds().unwrap();
    model.pointer_focus(
        &pet,
        Surface::Companion,
        (pin.x0 + pin.x1) / 2.0,
        (pin.y0 + pin.y1) / 2.0,
    );
    assert!(
        matches!(
            model.activate(&pet, Surface::Companion),
            Some(Command::TogglePin(_))
        ),
        "deepest focusable control wins over its row"
    );
    model.pointer_focus(&pet, Surface::Companion, -10.0, -10.0);
    assert!(!model.has_focus());
}

#[test]
fn ordinary_pointer_input_does_not_activate_semantic_keyboard_mode() {
    let mut pet = pet();
    pet.open_panel();
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let search = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::SearchInput)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    model.pointer_focus(&pet, Surface::Companion, search.x0 + 3.0, search.y0 + 3.0);
    assert!(!model.has_focus());
    assert!(
        model
            .text_input(&pet, Surface::Companion, "synthetic typed")
            .is_none()
    );
}

#[test]
fn gallery_preview_digits_remain_available_in_active_semantic_keyboard_mode() {
    let mut pet = pet();
    pet.open_cat_picker();
    let mut model = Model::new();
    model.update(&pet, Surface::Companion);
    model.move_focus(&pet, Surface::Companion, false);
    let command = model.text_input(&pet, Surface::Companion, "2");
    assert_eq!(command, Some(Command::Preview(1)));
    pet.apply_accessibility_command(command.unwrap());
    assert_eq!(pet.cat_picker.as_ref().unwrap().mode(), 1);
    for text in ["0", "5", "12", "a"] {
        assert!(model.text_input(&pet, Surface::Companion, text).is_none());
    }
    assert!(
        model.text_input(&pet, Surface::Flyout, "2").is_none(),
        "the inactive flyout cannot preview a companion gallery"
    );
}

#[test]
fn ordinary_search_select_all_edits_unicode_without_enabling_control_navigation() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.query = "한글".into();
    let mut model = Model::new();
    model.update(&pet, Surface::Companion);
    assert!(!model.has_focus());
    assert!(
        model.select_all(&pet, Surface::Companion),
        "ordinary search Ctrl+A must select its text without Ctrl+F6"
    );
    assert!(
        !model.has_focus(),
        "editor selection must preserve ordinary Tab source filtering"
    );
    assert_eq!(
        model.editor_key(&pet, Surface::Companion, NavKey::Backspace, false),
        (true, Some(Command::SetSearch(String::new())))
    );
}

#[test]
fn ordinary_selected_editor_supports_replacement_delete_and_legacy_tab_filter() {
    let mut pet = pet();
    pet.clips
        .add_copy("한글 synthetic".into(), Some("synthetic source".into()));
    pet.open_panel();
    pet.panel.query = "한글".into();
    let mut model = Model::new();
    assert!(model.select_all(&pet, Surface::Companion));
    let command = model.text_input(&pet, Surface::Companion, "대체🙂");
    assert_eq!(command, Some(Command::SetSearch("대체🙂".into())));
    pet.apply_accessibility_command(command.unwrap());
    assert_eq!(pet.panel.query, "대체🙂");
    assert!(!model.has_focus());
    assert!(model.select_all(&pet, Surface::Companion));
    assert_eq!(
        model.editor_key(&pet, Surface::Companion, NavKey::Delete, false),
        (true, Some(Command::SetSearch(String::new())))
    );
    assert_eq!(
        model.editor_key(&pet, Surface::Companion, NavKey::Tab, false),
        (false, None)
    );
    pet.panel_nav(NavKey::Tab);
    assert_eq!(pet.panel.source.as_deref(), Some("synthetic source"));
    assert!(!model.has_focus());
}

#[test]
fn ordinary_editor_selection_clears_on_other_pointer_control_and_context_close() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.query = "한글".into();
    let mut model = Model::new();
    assert!(model.select_all(&pet, Surface::Companion));
    let tree = model.update(&pet, Surface::Companion);
    let clear = named(&tree, "Clear history").1.bounds().unwrap();
    pet.panel.clear_armed = true;
    model.pointer_focus(&pet, Surface::Companion, clear.x0 + 3.0, clear.y0 + 3.0);
    assert!(pet.panel.clear_armed);
    assert!(!model.editor_focused(&pet, Surface::Companion));
    assert!(!model.has_focus());
    assert!(
        model
            .text_input(&pet, Surface::Companion, "synthetic replacement")
            .is_none()
    );
    assert!(model.select_all(&pet, Surface::Companion));
    pet.apply_accessibility_command(Command::Close);
    model.sync_focus(&pet, Surface::Companion);
    pet.open_panel();
    assert!(!model.editor_focused(&pet, Surface::Companion));
    assert!(
        model
            .text_input(&pet, Surface::Companion, "synthetic replacement")
            .is_none()
    );
}

fn selection_pixels(pm: &tiny_skia::Pixmap) -> Vec<(u32, u32)> {
    pm.pixels()
        .iter()
        .enumerate()
        .filter(|(_, pixel)| {
            pixel.red() == 176
                && pixel.green() == 207
                && pixel.blue() == 246
                && pixel.alpha() == 255
        })
        .map(|(index, _)| ((index as u32) % pm.width(), (index as u32) / pm.width()))
        .collect()
}
fn editor_canvas(pet: &Pet, density: f32) -> tiny_skia::Pixmap {
    let (w, h) = pet.canvas_size();
    let mut pm = tiny_skia::Pixmap::new(
        (w as f32 * density).ceil() as u32,
        (h as f32 * density).ceil() as u32,
    )
    .unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(255, 0, 255, 255));
    pm
}
fn save_editor_preview(pet: &Pet, model: &mut Model, density: f32, name: &str) {
    let Ok(directory) = std::env::var("CLIPCAT_EDITOR_PREVIEW_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let mut pm = editor_canvas(pet, density);
    pet.render_at_density(&mut pm, density);
    model.draw_editor_selection(pet, Surface::Companion, &mut pm, density);
    pm.save_png(directory.join(name)).unwrap();
}

#[test]
fn ordinary_unicode_selection_is_painted_without_touching_source_chip_or_border() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.w = crate::panel::MIN_W;
    pet.panel.source = Some("synthetic source application with a long name".into());
    pet.panel.query = "한글과 English 🙂 ".repeat(4);
    let mut model = Model::new();
    assert!(model.select_all(&pet, Surface::Companion));
    let l = pet.panel.active_layout();
    let mut pm = editor_canvas(&pet, 1.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    let pixels = selection_pixels(&pm);
    assert!(
        !pixels.is_empty(),
        "Ctrl+A must visibly highlight the selected query"
    );
    assert!(pixels.iter().all(|(x, y)| *x as f32 > l.search_x + 23.0
        && (*x as f32) < l.search_x + l.search_w - 7.0
        && *y as f32 >= l.search_y + 2.0
        && (*y as f32) < l.search_y + l.search_h - 2.0));
    for (x, y) in [
        (l.search_x + 10.0, l.search_y + l.search_h / 2.0),
        (l.search_x + 25.0, l.search_y + 5.0),
        (l.search_x + 1.0, l.search_y + 1.0),
    ] {
        let pixel = pm.pixel(x as u32, y as u32).unwrap();
        assert_eq!(
            (pixel.red(), pixel.green(), pixel.blue()),
            (255, 0, 255),
            "overlay must preserve magnifier, source chip and border"
        );
    }
    let mut retina = editor_canvas(&pet, 2.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut retina, 2.0);
    let scaled = selection_pixels(&retina);
    let bounds = |points: &[(u32, u32)]| {
        (
            points.iter().map(|p| p.0).min().unwrap(),
            points.iter().map(|p| p.0).max().unwrap(),
            points.iter().map(|p| p.1).min().unwrap(),
            points.iter().map(|p| p.1).max().unwrap(),
        )
    };
    let a = bounds(&pixels);
    let b = bounds(&scaled);
    for (single, double) in [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)] {
        assert!(
            (double as i32 - 2 * single as i32).abs() <= 2,
            "density is applied once"
        );
    }
    save_editor_preview(&pet, &mut model, 1.0, "editor-selection-1x.png");
    save_editor_preview(&pet, &mut model, 2.0, "editor-selection-2x.png");
}

#[test]
fn ordinary_editor_overlay_stays_absent_without_an_editing_selection() {
    let mut pet = pet();
    pet.open_panel();
    let mut model = Model::new();
    let mut pm = editor_canvas(&pet, 1.0);
    let before = pm.data().to_vec();
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    assert_eq!(pm.data(), before);
}

#[test]
fn unicode_caret_scrolls_to_home_and_end_and_is_painted_at_its_real_position() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.w = crate::panel::MIN_W;
    pet.panel.source = Some("synthetic source".into());
    pet.panel.query = format!("{}끝", "한글abc🙂 ".repeat(12));
    let mut model = Model::new();
    assert!(model.select_all(&pet, Surface::Companion));
    model.editor_key(&pet, Surface::Companion, NavKey::Home, false);
    let mut pm = editor_canvas(&pet, 1.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    let home = match &model.editor_overlay {
        Some((_, Some(overlay))) => {
            assert!(overlay.text.starts_with("한글"));
            assert!(overlay.selected.is_none());
            overlay.caret
        }
        _ => panic!("missing editor overlay"),
    };
    save_editor_preview(&pet, &mut model, 1.0, "editor-caret-home-1x.png");
    let pixel = pm
        .pixel(
            (home.x + home.w / 2.0) as u32,
            (home.y + home.h / 2.0) as u32,
        )
        .unwrap();
    assert!(
        pixel.red() < 180 && pixel.green() < 180,
        "the actual caret must be visible"
    );
    model.editor_key(&pet, Surface::Companion, NavKey::Right, false);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    let next = match &model.editor_overlay {
        Some((_, Some(overlay))) => overlay.caret,
        _ => unreachable!(),
    };
    assert!(
        next.x > home.x + 5.0,
        "one Hangul scalar moves the caret by a real glyph width"
    );
    model.editor_key(&pet, Surface::Companion, NavKey::End, false);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    if let Some((_, Some(overlay))) = &model.editor_overlay {
        assert!(overlay.text.ends_with('끝'));
        assert!(overlay.caret.x + overlay.caret.w <= overlay.viewport.x + overlay.viewport.w);
        assert!(overlay.caret.x > home.x + 10.0);
    } else {
        panic!("missing editor overlay");
    }
    save_editor_preview(&pet, &mut model, 1.0, "editor-caret-end-1x.png");
    model.editor_key(&pet, Surface::Companion, NavKey::Left, true);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    assert!(
        !selection_pixels(&pm).is_empty(),
        "a partial Unicode range is highlighted"
    );
}

#[test]
fn editor_overlay_reuses_one_raster_across_animation_and_replaces_it_for_density() {
    let mut pet = pet();
    pet.open_panel();
    pet.panel.query = "한글 synthetic".into();
    let mut model = Model::new();
    model.select_all(&pet, Surface::Companion);
    let mut pm = editor_canvas(&pet, 1.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    let snapshots = model.snapshot_builds;
    let rasters = model.overlay_rasters;
    for _ in 0..12 {
        pet.advance();
        model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    }
    assert_eq!(model.snapshot_builds, snapshots);
    assert_eq!(
        model.overlay_rasters, rasters,
        "animated paints must only blit the cached field image"
    );
    let mut retina = editor_canvas(&pet, 2.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut retina, 2.0);
    assert_eq!(model.overlay_rasters, rasters + 1);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    assert_eq!(
        model.overlay_rasters,
        rasters + 2,
        "only the current density raster is retained"
    );
    assert!(
        model.update_if_changed(&pet, Surface::Companion).is_some(),
        "paint caching never consumes the semantic tree update"
    );
}

#[test]
fn empty_selected_query_keeps_its_placeholder_and_visible_caret() {
    let mut pet = pet();
    pet.open_panel();
    let mut model = Model::new();
    model.select_all(&pet, Surface::Companion);
    let mut pm = editor_canvas(&pet, 1.0);
    model.draw_editor_selection(&pet, Surface::Companion, &mut pm, 1.0);
    let Some((_, Some(overlay))) = &model.editor_overlay else {
        panic!("missing empty editor overlay");
    };
    assert!(overlay.placeholder);
    assert!(!overlay.text.is_empty());
    assert!(selection_pixels(&pm).is_empty());
    assert!(overlay.caret.h > 8.0);
}

fn legacy_selected_tag_editor() -> (Pet, Model, NodeId, u64) {
    let mut pet = pet();
    pet.clips.add_copy("synthetic tag selection".into(), None);
    let id = pet.clips.by_index(0).unwrap().id;
    pet.open_panel();
    pet.panel.tag_edit = Some((id, "alpha, 한글".into()));
    pet.panel_nav(NavKey::SelectAll);
    assert!(pet.panel.tag_select_all);
    let mut model = Model::new();
    let tree = model.update(&pet, Surface::Companion);
    let (node_id, node) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput)
        .unwrap();
    let node_id = *node_id;
    assert_eq!(node.text_selection().unwrap().anchor.character_index, 0);
    assert_eq!(node.text_selection().unwrap().focus.character_index, 9);
    let command = model
        .action(&pet, Surface::Companion, &request(node_id, Action::Focus))
        .unwrap();
    pet.apply_accessibility_command(command);
    assert!(pet.panel.tag_select_all);
    (pet, model, node_id, id)
}

#[test]
fn assistive_tag_replacement_honors_the_existing_legacy_select_all_range() {
    let (pet, mut model, node, id) = legacy_selected_tag_editor();
    let mut req = request(node, Action::ReplaceSelectedText);
    req.data = Some(ActionData::Value("new".into()));
    assert_eq!(
        model.action(&pet, Surface::Companion, &req),
        Some(Command::SetTagsDraft {
            id,
            value: "new".into()
        })
    );
}

#[test]
fn tag_delete_and_selection_direction_match_the_range_published_before_focus() {
    for key in [NavKey::Backspace, NavKey::Delete] {
        let (pet, mut model, _, id) = legacy_selected_tag_editor();
        assert_eq!(
            model.editor_key(&pet, Surface::Companion, key, false),
            (
                true,
                Some(Command::SetTagsDraft {
                    id,
                    value: String::new()
                })
            )
        );
    }
    let (pet, mut model, node, _) = legacy_selected_tag_editor();
    model.editor_key(&pet, Surface::Companion, NavKey::Left, true);
    let tree = model.update(&pet, Surface::Companion);
    let selection = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == node)
        .unwrap()
        .1
        .text_selection()
        .unwrap();
    assert_eq!(
        (
            selection.anchor.character_index,
            selection.focus.character_index
        ),
        (0, 8)
    );
}
