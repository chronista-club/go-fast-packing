#![deny(unsafe_code)]

pub mod app;
mod appearance_window;
pub mod auth;
pub mod menu;
pub mod plan_edit;
pub mod plan_gpu;
pub mod plan_view;
pub mod startup;

pub use gfp_desktop_core::{
    appearance, box_case, box_drive, box_folders, case_setup, control, creo, drive_settings,
    echoes, estimate, estimate_documents, estimate_workspace, pages, phases, proc,
    session_snapshot, sketch_state, sources, workflow,
};
