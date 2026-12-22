//! The application: owns the viewer, forwards input to it and draws the panels, dialogs and windows.

use crate::about;
use crate::canvas::Canvas;
use crate::command::{self, Command};
use crate::dialogs::{self, ExitChoice, TargetDialog, TargetOutcome};
use crate::filmstrip::{self, Filmstrip};
use crate::resize::{Outcome as ResizeOutcome, ResizeDialog};
use crate::settings;
use crate::statusbar;
use crate::theme;
use crate::toast::{self, Toast};
use crate::toolbar;
use crate::zoom;
use egui::{Context, Key, Modifiers, ViewportCommand};
use px_app::{Notice, ResizeTarget, ResizeTargetChoice, Rotation, Settings, Viewer, i18n, t};
use std::collections::{BTreeMap, VecDeque};

/// Where the app is on its way out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitState {
    Running,
    /// The prompt about unsaved rotations is showing.
    Asking,
    /// Rotations are being written; the window closes when none are pending.
    Saving,
    /// Closing is allowed.
    Confirmed,
}

pub struct App {
    viewer: Viewer,
    canvas: Canvas,
    filmstrip: Filmstrip,
    keymap: command::Keymap,
    applied_keymap: BTreeMap<String, Vec<String>>,
    notices: VecDeque<Notice>,
    toast: Option<Toast>,
    resize: Option<ResizeDialog>,
    target: Option<TargetDialog>,
    settings: Option<settings::State>,
    about: bool,
    fullscreen: bool,
    exit: ExitState,
    title: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, viewer: Viewer) -> Self {
        let settings = viewer.settings().clone();
        i18n::set_language(settings.language);
        theme::apply(&cc.egui_ctx, &settings);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut app = Self {
            viewer,
            canvas: Canvas::new(),
            filmstrip: Filmstrip::new(),
            keymap: command::Keymap::default(),
            applied_keymap: BTreeMap::new(),
            notices: VecDeque::new(),
            toast: None,
            resize: None,
            target: None,
            settings: None,
            about: false,
            fullscreen: false,
            exit: ExitState::Running,
            title: String::new(),
        };
        app.rebuild_keymap(&settings.keymap);
        app
    }

    fn rebuild_keymap(&mut self, overrides: &BTreeMap<String, Vec<String>>) {
        let (keymap, problems) = command::resolve(overrides);
        for problem in problems {
            log::warn!("ignoring keymap entry {problem}");
        }
        command::install_hints(overrides);
        self.keymap = keymap;
        self.applied_keymap = overrides.clone();
    }

    /// Saves `new`, hands it to the viewer and applies what the UI itself shows (theme, language, shortcuts).
    fn apply_settings(&mut self, ctx: &Context, new: Settings) {
        if let Err(e) = new.save() {
            log::warn!("cannot save settings: {e}");
        }
        let old = self.viewer.settings();
        let relook = old.theme != new.theme || old.language != new.language;
        if new.keymap != self.applied_keymap {
            self.rebuild_keymap(&new.keymap);
        }
        i18n::set_language(new.language);
        if relook {
            theme::apply(ctx, &new);
        }
        self.viewer.set_settings(new);
    }

    fn update_settings(&mut self, ctx: &Context, change: impl FnOnce(&mut Settings)) {
        let mut new = self.viewer.settings().clone();
        change(&mut new);
        self.apply_settings(ctx, new);
    }

    fn modal_open(&self) -> bool {
        self.resize.is_some()
            || self.target.is_some()
            || matches!(self.exit, ExitState::Asking | ExitState::Saving)
    }

    /// Runs the shortcuts pressed this frame, and Esc to leave fullscreen.
    fn handle_keys(&mut self, ctx: &Context) {
        if self.modal_open() {
            return;
        }
        for command in command::pressed(ctx, &self.keymap) {
            self.run(ctx, command);
        }
        if self.fullscreen && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.set_fullscreen(ctx, false);
        }
    }

    fn run(&mut self, ctx: &Context, command: Command) {
        match command {
            Command::Open => self.open_dialog(),
            Command::Prev => self.viewer.prev(),
            Command::Next => self.viewer.next(),
            Command::First => self.viewer.first(),
            Command::Last => self.viewer.last(),
            Command::RotateCw => self.viewer.rotate_cw(),
            Command::RotateCcw => self.viewer.rotate_ccw(),
            Command::SaveRotation => self.save_rotation(),
            Command::Resize => self.open_resize(),
            Command::ZoomIn => self.canvas.zoom_by(zoom::STEP),
            Command::ZoomOut => self.canvas.zoom_by(1.0 / zoom::STEP),
            Command::ZoomFit => self.canvas.zoom_fit(),
            Command::ZoomActual => self.canvas.zoom_actual(),
            Command::Fullscreen => self.set_fullscreen(ctx, !self.fullscreen),
            Command::ToggleFilmstrip => {
                self.update_settings(ctx, |s| s.show_filmstrip = !s.show_filmstrip)
            }
            Command::Settings => self.open_settings(ctx),
            Command::About => self.open_about(ctx),
            Command::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn save_rotation(&mut self) {
        if self.viewer.rotation() != Rotation::R0 {
            self.viewer.save_rotation();
        }
    }

    fn set_fullscreen(&mut self, ctx: &Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    /// The system open dialog. It is modal by nature, so blocking here is acceptable.
    fn open_dialog(&mut self) {
        let mut dialog =
            rfd::FileDialog::new().add_filter(t("cmd.open"), px_core::SUPPORTED_EXTENSIONS);
        let folder = self.viewer.shown().and_then(|s| s.path.parent());
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        if let Some(path) = dialog.pick_file() {
            self.viewer.open(&path);
        }
    }

    fn open_resize(&mut self) {
        if let Some(size) = self.viewer.current_size() {
            self.resize = Some(ResizeDialog::new(size));
        }
    }

    fn open_settings(&mut self, ctx: &Context) {
        if self.settings.is_some() {
            settings::focus(ctx);
        } else {
            self.settings = Some(settings::State::new(self.viewer.settings()));
        }
    }

    fn open_about(&mut self, ctx: &Context) {
        if self.about {
            about::focus(ctx);
        }
        self.about = true;
    }

    /// Moves viewer notices into the toast queue and shows the next one when the toast is free.
    fn pull_notices(&mut self) {
        while let Some(notice) = self.viewer.take_notice() {
            if notice.error && self.exit == ExitState::Saving {
                self.exit = ExitState::Running;
            }
            self.notices.push_back(notice);
        }
        if self.toast.is_none() {
            self.toast = self.notices.pop_front().map(Toast::new);
        }
    }

    /// Opens the first file dropped on the window.
    fn open_dropped(&mut self, ctx: &Context) {
        let path = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = path {
            self.viewer.open(&path);
        }
    }

    /// Holds back a window close while rotations are unsaved and the user wants to be asked.
    fn handle_close(&mut self, ctx: &Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.exit == ExitState::Confirmed {
            return;
        }
        let ask = self.viewer.settings().confirm_unsaved_rotation;
        if ask && self.viewer.unsaved_rotations() > 0 {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.exit = ExitState::Asking;
        }
    }

    /// Closes the window once the rotations written for the exit prompt are done.
    fn finish_exit(&mut self, ctx: &Context) {
        if self.exit == ExitState::Saving && self.viewer.unsaved_rotations() == 0 {
            self.exit = ExitState::Confirmed;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let name = self
            .viewer
            .shown()
            .and_then(|s| s.path.file_name())
            .map(|n| n.to_string_lossy());
        let title = match name {
            Some(name) => format!("{} \u{2014} {name}", t("app.title")),
            None => t("app.title").to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn filmstrip_panel(&mut self, ui: &mut egui::Ui) {
        let shown = self.viewer.settings().show_filmstrip && self.viewer.entries().len() > 1;
        if !shown {
            return;
        }
        let frame = filmstrip::frame(ui.ctx());
        egui::Panel::bottom("filmstrip")
            .frame(frame)
            .resizable(false)
            .show(ui, |ui| self.filmstrip.show(ui, &mut self.viewer));
        if let Some(size) = self.filmstrip.take_resized() {
            self.update_settings(ui.ctx(), |s| s.filmstrip_size = size);
        }
    }

    /// Toolbar, filmstrip and canvas; returns the command a button asked for.
    fn panels(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let mut clicked = None;
        if !self.fullscreen {
            egui::Panel::top("toolbar").show(ui, |ui| clicked = toolbar::show(ui, &self.viewer));
        }
        if !self.fullscreen {
            egui::Panel::bottom("statusbar").show(ui, |ui| {
                let (viewer, canvas) = (&self.viewer, &mut self.canvas);
                clicked = statusbar::show(ui, viewer, canvas).or(clicked);
            });
            self.filmstrip_panel(ui);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show(ui, |ui| {
                clicked = self.canvas.show(ui, &mut self.viewer).or(clicked);
            });
        clicked
    }

    fn resize_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = self.resize.as_mut() else {
            return;
        };
        match dialog.show(ctx) {
            ResizeOutcome::Open => {}
            ResizeOutcome::Cancel => self.resize = None,
            ResizeOutcome::Apply(width, height) => {
                self.resize = None;
                self.start_resize(width, height);
            }
        }
    }

    /// Asks where to write the result, or uses the configured default.
    fn start_resize(&mut self, width: u32, height: u32) {
        let (ask, default) = {
            let s = self.viewer.settings();
            (s.ask_resize_target, s.resize_default_target)
        };
        if ask {
            self.target = Some(TargetDialog::new(width, height));
        } else {
            self.viewer
                .resize(width, height, ResizeTarget::from(default));
        }
    }

    fn target_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = self.target.as_mut() else {
            return;
        };
        let (width, height) = (dialog.width, dialog.height);
        match dialog.show(ctx) {
            TargetOutcome::Open => {}
            TargetOutcome::Cancel => self.target = None,
            TargetOutcome::Choose(choice, dont_ask) => {
                self.target = None;
                self.choose_target(ctx, choice, dont_ask);
                self.viewer
                    .resize(width, height, ResizeTarget::from(choice));
            }
        }
    }

    /// Remembers the choice when the user asked not to be asked again.
    fn choose_target(&mut self, ctx: &Context, choice: ResizeTargetChoice, dont_ask: bool) {
        if dont_ask {
            self.update_settings(ctx, |s| {
                s.ask_resize_target = false;
                s.resize_default_target = choice;
            });
        }
    }

    fn exit_dialogs(&mut self, ctx: &Context) {
        match self.exit {
            ExitState::Asking => {
                let choice = dialogs::exit_dialog(ctx, self.viewer.unsaved_rotations());
                self.exit_choice(ctx, choice);
            }
            ExitState::Saving => dialogs::saving_dialog(ctx),
            ExitState::Running | ExitState::Confirmed => {}
        }
    }

    fn exit_choice(&mut self, ctx: &Context, choice: ExitChoice) {
        match choice {
            ExitChoice::Open => {}
            ExitChoice::SaveAll => {
                self.viewer.save_all_rotations();
                self.exit = ExitState::Saving;
            }
            ExitChoice::Discard => {
                self.exit = ExitState::Confirmed;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ExitChoice::Cancel => self.exit = ExitState::Running,
        }
    }

    fn settings_window(&mut self, ctx: &Context) {
        let Some(state) = self.settings.as_mut() else {
            return;
        };
        let update = settings::show(ctx, self.viewer.settings(), state);
        if let Some(new) = update.apply {
            self.apply_settings(ctx, new);
        }
        if update.close {
            self.settings = None;
            settings::restore_look(ctx, self.viewer.settings());
        }
    }

    fn windows_and_toast(&mut self, ctx: &Context) {
        self.settings_window(ctx);
        if self.about && about::show(ctx) {
            self.about = false;
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|toast| !toast::show(ctx, toast))
        {
            self.toast = None;
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        crate::startup::milestone(&crate::startup::FIRST_FRAME, "first frame");
        self.viewer.poll();
        if self.viewer.status() == px_app::LoadStatus::Ready {
            crate::startup::milestone(&crate::startup::FIRST_IMAGE, "first image");
        }
        self.pull_notices();
        self.open_dropped(ctx);
        self.handle_close(ctx);
        self.finish_exit(ctx);
        self.update_title(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_keys(&ctx);
        if let Some(command) = self.panels(ui) {
            self.run(&ctx, command);
        }
        self.resize_dialog(&ctx);
        self.target_dialog(&ctx);
        self.exit_dialogs(&ctx);
        self.windows_and_toast(&ctx);
    }
}
