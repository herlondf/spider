//! Brazilian Portuguese. One table per area of the app, so they can be edited
//! independently. The same English key may appear in several tables, but must
//! then have the same translation (checked by a test).

mod account_sync;
mod activity;
mod ai;
mod assistant;
mod commands;
mod common;
mod details;
mod diff;
mod editing;
mod extras;
mod file_history;
mod flow;
mod fork_tools;
mod health;
mod history;
mod hooks;
mod hosted;
mod local;
mod main;
mod main_menu;
mod parts;
mod preferences;
mod refs;
mod repos;
mod review;
mod safety;
mod setup;
mod sidebar;
mod stacks;
mod structural;
mod sweep_a;
mod sweep_b;
mod sweep_c;
mod sync;
mod terminal;
mod themes;
mod toolbar;
mod update;
mod ux;
mod views;
mod visual;

pub static TABLES: &[&[(&str, &str)]] = &[
    account_sync::T,
    activity::T,
    ai::T,
    assistant::T,
    commands::T,
    common::T,
    details::T,
    diff::T,
    main::T,
    main_menu::T,
    parts::T,
    editing::T,
    extras::T,
    file_history::T,
    flow::T,
    fork_tools::T,
    health::T,
    history::T,
    hooks::T,
    hosted::T,
    local::T,
    preferences::T,
    refs::T,
    repos::T,
    review::T,
    safety::T,
    setup::T,
    sidebar::T,
    stacks::T,
    sweep_b::T,
    sweep_c::T,
    themes::T,
    sync::T,
    terminal::T,
    toolbar::T,
    views::T,
    update::T,
    ux::T,
    structural::T,
    sweep_a::T,
    visual::T,
];
