#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")] // no console window on Windows

fn main() {
    workify_connext_lib::main()
}
