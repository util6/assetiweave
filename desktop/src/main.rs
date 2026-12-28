#![cfg_attr(test, allow(clippy::disallowed_methods))]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    assetiweave_lib::run();
}
