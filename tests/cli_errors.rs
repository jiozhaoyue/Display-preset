use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_display-rig"))
        .args(args)
        .output()
        .expect("failed to run display-rig")
}

#[test]
fn help_lists_core_commands() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--preset"));
    assert!(stdout.contains("--touch-bind"));
    assert!(stdout.contains("--layout"));
}

#[test]
fn invalid_angle_exits_2() {
    let output = run(&["--rotate", "any", "45"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn missing_preset_exits_4() {
    let output = run(&["--preset", "apply", "__display_rig_missing_preset__"]);
    assert_eq!(output.status.code(), Some(4));
}
