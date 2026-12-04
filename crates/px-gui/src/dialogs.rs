//! Small modal questions: where a resize is written, and what to do with unsaved rotations on exit.

use crate::modal::{button, button_row, modal, pick, primary_button};
use egui::{Context, Spinner};
use px_app::{ResizeTargetChoice, t, tn};

/// A resize waiting for the copy / original decision.
pub struct TargetDialog {
    pub width: u32,
    pub height: u32,
    dont_ask: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TargetOutcome {
    Open,
    Cancel,
    /// The chosen target and whether to stop asking.
    Choose(ResizeTargetChoice, bool),
}

impl TargetDialog {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            dont_ask: false,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> TargetOutcome {
        let mut outcome = TargetOutcome::Open;
        let closed = modal(ctx, "px-resize-target", |ui| {
            ui.heading(t("resize_target.title"));
            ui.label(t("resize_target.question"));
            ui.checkbox(&mut self.dont_ask, t("resize_target.dont_ask"));
            let dont_ask = self.dont_ask;
            button_row(ui, |ui| {
                let copy = primary_button(ui, t("resize_target.copy")).clicked();
                let original = button(ui, t("resize_target.original")).clicked();
                let cancel = button(ui, t("resize_target.cancel")).clicked();
                pick(
                    &mut outcome,
                    [
                        (
                            copy,
                            TargetOutcome::Choose(ResizeTargetChoice::Copy, dont_ask),
                        ),
                        (
                            original,
                            TargetOutcome::Choose(ResizeTargetChoice::Original, dont_ask),
                        ),
                        (cancel, TargetOutcome::Cancel),
                    ],
                );
            });
            outcome != TargetOutcome::Open
        });
        if closed && outcome == TargetOutcome::Open {
            outcome = TargetOutcome::Cancel;
        }
        outcome
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExitChoice {
    Open,
    SaveAll,
    Discard,
    Cancel,
}

/// The exit prompt for `unsaved` images with a pending rotation.
pub fn exit_dialog(ctx: &Context, unsaved: usize) -> ExitChoice {
    let mut choice = ExitChoice::Open;
    let closed = modal(ctx, "px-exit", |ui| {
        ui.heading(t("exit.title"));
        ui.label(tn("exit.question", unsaved as u64, &[]));
        button_row(ui, |ui| {
            if primary_button(ui, t("exit.save")).clicked() {
                choice = ExitChoice::SaveAll;
            }
            if button(ui, t("exit.discard")).clicked() {
                choice = ExitChoice::Discard;
            }
            if button(ui, t("exit.cancel")).clicked() {
                choice = ExitChoice::Cancel;
            }
        });
        choice != ExitChoice::Open
    });
    if closed && choice == ExitChoice::Open {
        choice = ExitChoice::Cancel;
    }
    choice
}

/// Shown while the pending rotations are written before the app closes.
pub fn saving_dialog(ctx: &Context) {
    modal(ctx, "px-exit-saving", |ui| {
        ui.horizontal(|ui| {
            ui.add(Spinner::new());
            ui.label(t("status.loading"));
        });
        false
    });
}
