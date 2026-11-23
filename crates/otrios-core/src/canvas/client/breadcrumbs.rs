// SPDX-License-Identifier: LGPL-3.0-only
//! Local navigation follows admitted catalog placement, independently of app state.
use super::*;
use crate::dashboard::components::{canvas, text};
use otrios_interfaces::{
    scene::{Primitive, Rect, SwitchSemantics},
    spaces::Discovery,
};
pub(super) const BASE: u32 = 4_100_100_000;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Navigate(String),
    Menu,
    AddSpace,
    ReviewDeleted,
    Close,
    Profile,
    SignIn,
    SignOut,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub label: String,
    pub path: String,
    action: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Trail {
    pub items: Vec<Item>,
    pub host: bool,
    pub admin: bool,
    pub preference: shell_style::Preference,
    pub account_open: bool,
    pub name: String,
    pub identity: Option<String>,
    pub sign_in: bool,
    commands: BTreeMap<u8, Command>,
}
impl Trail {
    pub fn new(
        catalog: &Catalog,
        app: &str,
        snapshot: Option<&Discovery>,
        space: Option<&str>,
        ui: &Ui,
        host: bool,
    ) -> Result<Self> {
        let entry = catalog
            .apps
            .iter()
            .find(|e| e.app.id == app)
            .ok_or("Missing navigation entry")?;
        let mut items = vec![Item {
            label: "OTriOS".into(),
            path: String::new(),
            action: None,
        }];
        if !entry.path.is_empty() {
            let admitted =
                snapshot.and_then(|s| s.spaces.iter().find(|s| Some(s.id.as_str()) == space));
            let mut parents = catalog
                .apps
                .iter()
                .filter(|e| {
                    !e.path.is_empty()
                        && entry
                            .path
                            .strip_prefix(&e.path)
                            .is_some_and(|tail| tail.starts_with('/'))
                })
                .filter(|e| admitted.is_none_or(|s| s.apps.iter().any(|a| a.app == e.app.id)))
                .collect::<Vec<_>>();
            parents.sort_by_key(|e| e.path.len());
            items.extend(parents.into_iter().map(|e| Item {
                label: e.app.title.clone(),
                path: e.path.clone(),
                action: None,
            }));
            items.push(Item {
                label: entry.app.title.clone(),
                path: entry.path.clone(),
                action: None,
            });
        }
        let mut actions = (0..=u8::MAX)
            .rev()
            .filter(|action| !ui.navigation.iter().any(|n| n.action == *action));
        let ancestors = items.len().saturating_sub(1);
        for item in items.iter_mut().take(ancestors) {
            item.action = Some(actions.next().ok_or("Navigation control budget exceeded")?);
        }
        let mut commands = items
            .iter()
            .filter_map(|i| {
                i.action
                    .map(|action| (action, Command::Navigate(i.path.clone())))
            })
            .collect::<BTreeMap<_, _>>();
        for command in [
            Command::Menu,
            Command::AddSpace,
            Command::ReviewDeleted,
            Command::Close,
            Command::Profile,
            Command::SignIn,
            Command::SignOut,
        ] {
            commands.insert(
                actions.next().ok_or("Shell control budget exceeded")?,
                command,
            );
        }
        let identity = snapshot.and_then(|s| s.identity.clone());
        let name = snapshot
            .and_then(|s| s.profile.as_ref().map(|p| p.name.clone()))
            .or_else(|| identity.clone())
            .unwrap_or_else(|| "Visitor".into());
        Ok(Self {
            items,
            host,
            admin: snapshot.is_some_and(|s| {
                s.identity.is_some()
                    && s.spaces
                        .iter()
                        .any(|space| space.role == Some(otrios_interfaces::spaces::Role::Admin))
            }),
            preference: shell_style::Preference::System,
            account_open: false,
            name,
            identity,
            sign_in: true,
            commands,
        })
    }
    pub fn command(&self, action: u8) -> Option<Command> {
        self.commands.get(&action).cloned()
    }
    fn action(&self, command: &Command) -> u8 {
        *self
            .commands
            .iter()
            .find(|(_, c)| *c == command)
            .expect("registered shell command")
            .0
    }
}
fn find_mut(root: &mut SceneNode, id: u32) -> Option<&mut SceneNode> {
    if root.id == id {
        return Some(root);
    }
    root.children
        .iter_mut()
        .find_map(|child| find_mut(child, id))
}
fn replace(root: &mut SceneNode, id: u32, node: &SceneNode) -> bool {
    if root.id == id {
        *root = node.clone();
        return true;
    }
    root.children
        .iter_mut()
        .any(|child| replace(child, id, node))
}
/// Narrow phone headers use a second location row instead of shrinking targets.
pub(in crate::canvas) fn compact_extra(width: f32) -> f32 {
    if width < 600. { 36. } else { 0. }
}
/// Supply icon paint before scroll clipping adjusts control frames and children.
pub(super) fn present_host_icons(root: &mut SceneNode, mount: &Mount) {
    if mount.breadcrumbs.as_ref().is_some_and(|trail| trail.host) {
        fn edit_icons(node: &mut SceneNode, color: [u8; 4]) {
            let label = node
                .semantics
                .as_ref()
                .map(|s| s.label.as_str())
                .unwrap_or("");
            let done = label.starts_with("Done editing Space:");
            if done || label.starts_with("Edit Space:") {
                let base = BASE + 1000 + node.id * 3;
                let points = if done {
                    vec![[13., 24.], [21., 32.], [35., 16.]]
                } else {
                    vec![
                        [13., 35.],
                        [15., 28.],
                        [30., 13.],
                        [35., 18.],
                        [20., 33.],
                        [13., 35.],
                    ]
                };
                node.children = vec![crate::dashboard::components::node(
                    base,
                    Rect::new(0., 0., 48., 48.),
                    Primitive::Path {
                        points,
                        width: 2.5,
                        color,
                    },
                )];
                return;
            }
            for child in &mut node.children {
                edit_icons(child, color);
            }
        }
        edit_icons(root, mount.shell_appearance.palette().text);
    }
}
/// Free space in the first navigation row, measured with its actual labels.
pub(super) fn drawing_toolbar_slot(mount: &Mount) -> Option<[f32; 2]> {
    let trail = mount.breadcrumbs.as_ref()?;
    if compact_extra(mount.viewport[0]) > 0. {
        return None;
    }
    let measure = |value: &str| {
        mount
            .font
            .as_ref()
            .map_or(value.chars().count() as f32 * 20., |font| {
                font.text_width(value, otrios_interfaces::theme::HEADER_FONT_SCALE as f32)
            })
    };
    let mut end = 24.;
    for (index, item) in trail.items.iter().enumerate() {
        if index > 0 {
            end += measure(">") + 24.;
        }
        end += measure(&item.label) + 20.;
    }
    let start = end + 16.;
    let right = mount.viewport[0]
        - 24.
        - if trail.identity.is_some() { 60. } else { 108. }
        - if trail.admin { 72. } else { 0. }
        - 24.;
    (right - start >= 6. * 48.).then_some([start, right])
}
pub(super) fn present(root: &mut SceneNode, mount: &Mount) {
    if matches!(
        mount.ui.presentation,
        Some(Presentation::TouchPad {
            ink: Some(otrios_interfaces::canvas::InkOptions {
                fullscreen: true,
                ..
            }),
            ..
        })
    ) {
        return;
    }
    let Some(trail) = &mount.breadcrumbs else {
        return;
    };
    fn remove_account_actions(node: &mut SceneNode, ui: &Ui) {
        node.children.retain(|child| !matches!(child.responder,Some(TouchResponder::Activate(Action::AppEvent(control))) if ui.handlers.iter().any(|h|h.control==control&&h.operation==Operation::SignOut)));
        for child in &mut node.children {
            remove_account_actions(child, ui);
        }
    }
    remove_account_actions(root, &mount.ui);

    let designer = mount.designer.as_ref().filter(|d| d.focus_layout());
    let palette = mount.shell_appearance.palette();
    let (foreground, divider) = (palette.text, palette.divider);
    let compact = compact_extra(mount.viewport[0]) > 0.;
    let scale = if compact {
        2
    } else {
        otrios_interfaces::theme::HEADER_FONT_SCALE
    };
    let height = mount
        .font
        .as_ref()
        .map_or(40., |f| f.metrics().line_height(scale as f32));
    let row_height = if compact { 48. } else { 60. };
    let y = (row_height - height) / 2.;
    let width = if mount.chat.is_some() {
        find_mut(root, 7_000_000)
            .map(|header| match header.primitive {
                Primitive::Viewport { scale } => header.frame.width / scale,
                _ => header.frame.width,
            })
            .unwrap_or(root.frame.width)
    } else {
        root.frame.width
    } - 48.;
    let measure = |value: &str| {
        mount
            .font
            .as_ref()
            .map_or(value.chars().count() as f32 * 20., |f| {
                f.text_width(value, scale as f32)
            })
    };
    let mut children = vec![];
    let mut x = 0.;
    let mut row = 0.;
    for (index, item) in trail.items.iter().enumerate() {
        if compact && index == 1 {
            x = 0.;
            row = row_height;
        }
        if index > 0 {
            children.push(text(
                BASE + index as u32 * 4,
                Rect::new(x, y + row, 24., height),
                ">",
                scale,
                foreground,
            ));
            x += measure(">") + 24.;
        }
        let item_width = measure(&item.label) + 8.;
        let mut node = canvas(
            BASE + index as u32 * 4 + 1,
            Rect::new(x, row, item_width, row_height),
            vec![text(
                BASE + index as u32 * 4 + 2,
                Rect::new(0., y, item_width, height),
                &item.label,
                scale,
                foreground,
            )],
        );
        if let Some(action) = item.action {
            node.responder = Some(TouchResponder::Activate(Action::AppNavigate(action)));
            node.semantics = Some(SwitchSemantics {
                label: if item.path.is_empty() {
                    "Back to OTriOS".into()
                } else {
                    item.label.clone()
                },
                checked: false,
            });
        }
        children.push(node);
        x += item_width + 12.;
    }
    let mut line = crate::dashboard::components::background(BASE + 100, width, 1., divider, 0.);
    let header_height = 72.
        + if compact && trail.items.len() > 1 {
            36.
        } else {
            0.
        };
    line.frame = Rect::new(0., header_height - 1., width, 1.);
    line.responder = Some(TouchResponder::PassThrough);
    children.push(line);
    let caption = trail
        .identity
        .as_ref()
        .map(|_| {
            trail
                .name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string()
        })
        .unwrap_or_else(|| "Sign in".into());
    let account_width = if trail.identity.is_some() { 60. } else { 108. };
    let mut account_children = vec![];
    if trail.identity.is_some() {
        let mut circle = crate::dashboard::components::node(
            BASE + 202,
            Rect::new(4., 4., 52., 52.),
            Primitive::Circle {
                color: if mount.shell_appearance == oib_workspace::Appearance::Dark {
                    [61, 52, 37, 255]
                } else {
                    [238, 229, 210, 255]
                },
            },
        );
        circle.responder = Some(TouchResponder::PassThrough);
        account_children.push(circle);
    }
    let caption_scale = if trail.identity.is_some() { scale } else { 2 };
    let caption_height = mount
        .font
        .as_ref()
        .map_or(32., |f| f.metrics().line_height(caption_scale as f32));
    let caption_width = mount
        .font
        .as_ref()
        .map_or(60., |f| f.text_width(&caption, caption_scale as f32));
    account_children.push(text(
        BASE + 201,
        Rect::new(
            (account_width - caption_width) / 2.,
            (60. - caption_height) / 2.,
            caption_width + 4.,
            caption_height,
        ),
        &caption,
        caption_scale,
        foreground,
    ));
    let mut account = canvas(
        BASE + 200,
        Rect::new(
            width - account_width - if trail.admin { 72. } else { 0. },
            -2.,
            account_width,
            60.,
        ),
        account_children,
    );
    account.responder = Some(TouchResponder::Activate(Action::AppNavigate(trail.action(
        if trail.identity.is_some() {
            &Command::Profile
        } else {
            &Command::SignIn
        },
    ))));
    account.semantics = Some(SwitchSemantics {
        label: if trail.identity.is_some() {
            "Profile"
        } else {
            "Sign in"
        }
        .into(),
        checked: false,
    });
    children.push(account);
    if trail.admin {
        let mut lines = vec![];
        for (i, y) in [18., 28., 38.].into_iter().enumerate() {
            let mut line = crate::dashboard::components::background(
                BASE + 211 + i as u32,
                28.,
                3.,
                foreground,
                1.5,
            );
            line.frame.x = 16.;
            line.frame.y = y;
            line.responder = Some(TouchResponder::PassThrough);
            lines.push(line);
        }
        let mut menu = canvas(BASE + 210, Rect::new(width - 60., -2., 60., 60.), lines);
        menu.responder = Some(TouchResponder::Activate(Action::AppNavigate(
            trail.action(&Command::Menu),
        )));
        menu.semantics = Some(SwitchSemantics {
            label: "Spaces menu".into(),
            checked: trail.account_open,
        });
        children.push(menu);
    }
    // The top gutter belongs to the first-row controls. Keep their painted
    // children in place while making the whole visible header edge hittable.
    for child in &mut children {
        child.frame.y += 24.;
        if child.frame.y <= 24. && matches!(child.responder, Some(TouchResponder::Activate(_))) {
            let inset = child.frame.y;
            child.frame.y = 0.;
            child.frame.height += inset;
            for paint in &mut child.children {
                paint.frame.y += inset;
            }
        }
    }
    let header = canvas(
        BASE + 101,
        Rect::new(24., 0., width.max(1.), header_height + 24.),
        children,
    );
    if mount.chat.is_some()
        && let Some(chat_header) = find_mut(root, 7_000_000)
    {
        chat_header.children.retain(|child| {
            matches!(
                child.responder,
                Some(TouchResponder::Activate(Action::Clipboard(_)))
            ) || child
                .semantics
                .as_ref()
                .is_some_and(|s| matches!(s.label.as_str(), "Participants" | "Chat identity"))
        });
        chat_header.children.insert(0, header);
        return;
    }
    // The drawing background is a retained world surface. Its header belongs
    // after that surface so it remains visible and interactive in the overlay.
    if mount.drawing.is_some() {
        let mut backdrop = crate::dashboard::components::background(
            BASE + 103,
            mount.viewport[0],
            header_height + 24.,
            palette.background,
            0.,
        );
        backdrop.responder = Some(TouchResponder::Consume);
        root.children.push(backdrop);
        root.children.push(header);
        return;
    }
    if !trail.host
        && designer.is_none()
        && let Some(original) = mount
            .layout
            .blueprint()
            .templates
            .first()
            .and_then(|t| t.root.children.get(1))
        && replace(root, u32::from(original.id), &header)
    {
        return;
    }
    // Before content/overlays so keyboards and modal barriers retain priority.
    if trail.host {
        root.children.retain(|n| {
            !(n.frame.y < 104.
                && n.semantics
                    .as_ref()
                    .is_some_and(|s| matches!(s.label.as_str(), "Profile" | "Sign in")))
        });
    }
    let index = if trail.host {
        root.children
            .iter()
            .position(|n| {
                n.frame.y == 0.
                    && n.frame.height
                        == super::super::host_ui::map_top(mount.viewport[0], trail.items.len() > 1)
            })
            .map(|index| index + 1)
    } else {
        None
    }
    .unwrap_or(root.children.len().min(1));
    root.children.insert(index, header);
}

fn menu_button(
    trail: &Trail,
    id: u32,
    frame: Rect,
    label: &str,
    command: Command,
    selected: bool,
    p: oib_workspace::Palette,
) -> SceneNode {
    let mut background = crate::dashboard::components::background(
        id + 1,
        frame.width,
        frame.height,
        if selected { p.selected } else { p.surface },
        12.,
    );
    background.responder = Some(TouchResponder::PassThrough);
    let mut node = canvas(
        id,
        frame,
        vec![
            background,
            text(
                id + 2,
                Rect::new(12., 12., frame.width - 24., 32.),
                label,
                2,
                if selected { p.background } else { p.text },
            ),
        ],
    );
    node.responder = Some(TouchResponder::Activate(Action::AppNavigate(
        trail.action(&command),
    )));
    node.semantics = Some(SwitchSemantics {
        label: label.into(),
        checked: selected,
    });
    node
}
pub(super) fn present_account(root: &mut SceneNode, mount: &Mount) {
    let Some(trail) = mount
        .breadcrumbs
        .as_ref()
        .filter(|t| t.account_open && t.admin)
    else {
        return;
    };
    // Paint the current view as an inert backdrop while the Spaces menu owns input.
    for child in &mut root.children {
        child.responder = Some(TouchResponder::PassThrough);
        child.semantics = None;
    }
    let p = mount.shell_appearance.palette();
    let width = 360_f32.min(root.frame.width - 32.).max(240.);
    let x = (root.frame.width - width - 24.).max(8.);
    let top = (root.frame.height - 196.).clamp(8., 100.);
    let mut dismiss = canvas(
        BASE + 300,
        Rect::new(0., 0., root.frame.width, root.frame.height),
        vec![],
    );
    dismiss.responder = Some(TouchResponder::Activate(Action::AppNavigate(
        trail.action(&Command::Close),
    )));
    dismiss.semantics = Some(SwitchSemantics {
        label: "Close spaces menu".into(),
        checked: false,
    });
    let mut background =
        crate::dashboard::components::background(BASE + 301, width, 188., p.surface, 12.);
    background.frame = Rect::new(x, top, width, 188.);
    background.responder = Some(TouchResponder::Consume);
    let mut children = vec![
        text(
            BASE + 302,
            Rect::new(16., 16., width - 32., 32.),
            "Spaces",
            2,
            p.text,
        ),
        menu_button(
            trail,
            BASE + 330,
            Rect::new(16., 60., width - 32., 52.),
            "Add Space",
            Command::AddSpace,
            false,
            p,
        ),
        menu_button(
            trail,
            BASE + 334,
            Rect::new(16., 120., width - 32., 52.),
            "Review Deleted",
            Command::ReviewDeleted,
            false,
            p,
        ),
    ];
    let mut fill =
        crate::dashboard::components::background(BASE + 304, width - 2., 186., p.surface, 11.);
    fill.frame = Rect::new(1., 1., width - 2., 186.);
    fill.responder = Some(TouchResponder::PassThrough);
    children.insert(0, fill);
    background.frame = Rect::new(0., 0., width, 188.);
    background.responder = Some(TouchResponder::PassThrough);
    children.insert(0, background);
    let mut panel = canvas(BASE + 305, Rect::new(x, top, width, 188.), children);
    panel.responder = Some(TouchResponder::Consume);
    dismiss.children.push(panel);
    fn count(node: &SceneNode) -> usize {
        1 + node.children.iter().map(count).sum::<usize>()
    }
    if count(root) + count(&dismiss) > crate::dashboard::scene::MAX_NODES {
        // A full admitted app can spend its entire scene budget. Keep Spaces
        // controls available without retaining a second interactive execution.
        root.children.clear();
        root.children.push(crate::dashboard::components::background(
            BASE + 306,
            root.frame.width,
            root.frame.height,
            p.background,
            0.,
        ));
    }
    root.children.push(dismiss);
}
impl Client {
    pub(super) fn shell_command(&mut self, command: Command) -> Result<bool> {
        match command {
            Command::Navigate(path) => {
                self.navigate(&path)?;
            }
            Command::Menu | Command::Close => {
                if matches!(command, Command::Menu)
                    && !self
                        .active
                        .as_ref()
                        .and_then(|m| m.breadcrumbs.as_ref())
                        .is_some_and(|t| t.admin)
                {
                    return Ok(false);
                }
                if self.active.as_ref().is_some_and(|m| {
                    m.local_modal_open() && !m.breadcrumbs.as_ref().is_some_and(|t| t.account_open)
                }) {
                    return Ok(false);
                }
                let m = self.active.as_mut().ok_or("No Canvas")?;
                if let Some(trail) = &mut m.breadcrumbs {
                    trail.account_open = matches!(command, Command::Menu) && !trail.account_open;
                }
                m.invalidate();
            }
            Command::AddSpace | Command::ReviewDeleted => {
                if !self
                    .active
                    .as_ref()
                    .and_then(|m| m.breadcrumbs.as_ref())
                    .is_some_and(|t| t.admin)
                {
                    return Ok(false);
                }
                let pane = if matches!(command, Command::AddSpace) {
                    super::super::host_ui::Pane::Create
                } else {
                    super::super::host_ui::Pane::DeletedSpaces
                };
                if let Some(m) = &mut self.active {
                    if let Some(trail) = &mut m.breadcrumbs {
                        trail.account_open = false;
                    }
                    m.invalidate();
                }
                self.open_host_pane(pane)?;
            }
            Command::Profile => {
                if let Some(m) = &mut self.active {
                    if let Some(trail) = &mut m.breadcrumbs {
                        trail.account_open = false;
                    }
                    m.invalidate();
                }
                self.open_profile()?;
            }
            Command::SignIn => {
                if let Some(trail) = self.active.as_mut().and_then(|m| m.breadcrumbs.as_mut()) {
                    trail.account_open = false;
                }
                self.sign_in_requested = true;
                self.auth_required = true;
                if let Some(m) = &mut self.active {
                    m.invalidate();
                }
            }
            Command::SignOut => {
                if let Some(m) = &mut self.active {
                    if let Some(trail) = &mut m.breadcrumbs {
                        trail.account_open = false;
                    }
                    m.invalidate();
                }
                if !self.request_leave(oib_leave::Target::SignOut)? {
                    self.sign_out_requested = true;
                }
            }
        }
        Ok(true)
    }
    pub(super) fn open_profile(&mut self) -> Result<bool> {
        self.open_host_pane(super::super::host_ui::Pane::Profile)
    }
    pub(super) fn open_host_pane(&mut self, pane: super::super::host_ui::Pane) -> Result<bool> {
        if self.request_leave(oib_leave::Target::HostPane(pane.clone()))? {
            return Ok(true);
        }
        self.host.requested_pane = Some(pane);
        self.show_spaces()
    }
}
