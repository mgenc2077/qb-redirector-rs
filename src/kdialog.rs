use std::process::Command;

const TITLE: &str = "qBittorrent Router";

fn radiolist_args(labels: &[String], default_index: usize) -> Vec<String> {
    let mut args = vec![
        "--radiolist".to_string(),
        "Where do you want to send this torrent?".to_string(),
    ];
    for (index, label) in labels.iter().enumerate() {
        args.push(index.to_string());
        args.push(label.clone());
        args.push(if index == default_index { "on" } else { "off" }.to_string());
    }
    args.push("--title".to_string());
    args.push(TITLE.to_string());
    args
}

/// Shows a radiolist chooser. Returns the selected index, or `None` if the
/// user cancelled.
pub fn radiolist(labels: &[String], default_index: usize) -> Result<Option<usize>, String> {
    let output = Command::new("kdialog")
        .args(radiolist_args(labels, default_index))
        .output()
        .map_err(|e| format!("Could not run kdialog: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let choice = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if choice.is_empty() {
        return Ok(None);
    }
    let index: usize = choice
        .parse()
        .map_err(|_| format!("Unexpected kdialog output: {choice:?}"))?;
    if index >= labels.len() {
        return Err(format!("Unexpected kdialog choice: {index}"));
    }
    Ok(Some(index))
}

/// A `--geometry` value big enough to show the longest label and as many
/// rows as fit. kdialog does not size list dialogs to their contents, so the
/// size is estimated from the text (wide CJK characters count double) and
/// capped so the dialog still fits a 1080p screen.
fn list_geometry(labels: &[String]) -> String {
    const CHAR_WIDTH: usize = 9; // px, generous for a 10pt UI font
    const ROW_HEIGHT: usize = 30;
    let columns = labels
        .iter()
        .map(|label| {
            label
                .chars()
                .map(|c| if c >= '\u{2E80}' { 2 } else { 1 })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    // Extra room for the checkbox, margins and scrollbar / prompt and buttons.
    let width = (columns * CHAR_WIDTH + 120).clamp(500, 1600);
    let height = (labels.len() * ROW_HEIGHT + 160).clamp(300, 900);
    format!("{width}x{height}")
}

/// Shows a checklist with every entry preselected. Returns the indices of
/// the entries left checked, or `None` if the user cancelled.
pub fn checklist(question: &str, labels: &[String]) -> Result<Option<Vec<usize>>, String> {
    let mut args = vec!["--checklist".to_string(), question.to_string()];
    for (index, label) in labels.iter().enumerate() {
        args.push(index.to_string());
        args.push(label.clone());
        args.push("on".to_string());
    }
    args.push("--geometry".to_string());
    args.push(list_geometry(labels));
    args.push("--title".to_string());
    args.push(TITLE.to_string());
    let output = Command::new("kdialog")
        .args(args)
        .output()
        .map_err(|e| format!("Could not run kdialog: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    // stdout holds the checked tags as quoted, space-separated numbers,
    // e.g. `"0" "2"`.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut selected = Vec::new();
    for token in stdout.split_whitespace() {
        let index: usize = token
            .trim_matches('"')
            .parse()
            .map_err(|_| format!("Unexpected kdialog output: {token:?}"))?;
        selected.push(index);
    }
    Ok(Some(selected))
}

/// Shows a text input box. Returns the entered value, or `None` if the user
/// cancelled.
pub fn input_box(prompt: &str, initial: &str) -> Result<Option<String>, String> {
    let output = Command::new("kdialog")
        .args(["--inputbox", prompt, initial, "--title", TITLE])
        .output()
        .map_err(|e| format!("Could not run kdialog: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&output.stdout).trim().to_string()))
}

pub fn success_popup(message: &str) {
    let _ = Command::new("kdialog")
        .args(["--passivepopup", message, "3", "--title", TITLE])
        .status();
}

/// What the user chose in the "login failed" dialog.
#[derive(Debug, PartialEq)]
pub enum LoginChoice {
    Retry,
    /// Carry on without this instance (only offered when `allow_skip`).
    Skip,
    Cancel,
}

fn login_failed_args(message: &str, allow_skip: bool) -> Vec<String> {
    let mut args = vec![
        if allow_skip { "--warningyesnocancel" } else { "--warningyesno" }.to_string(),
        message.to_string(),
        "--yes-label".to_string(),
        "Retry login".to_string(),
        "--no-label".to_string(),
    ];
    if allow_skip {
        args.push("Continue without it".to_string());
        args.push("--cancel-label".to_string());
    }
    args.push("Cancel".to_string());
    args.push("--title".to_string());
    args.push(TITLE.to_string());
    args
}

/// Shows a login error with a "Retry login" button. With `allow_skip` there
/// is also a "Continue without it" button. Closing the dialog cancels.
pub fn login_failed_dialog(message: &str, allow_skip: bool) -> LoginChoice {
    let status = Command::new("kdialog")
        .args(login_failed_args(message, allow_skip))
        .status();
    // kdialog exits 0 for "yes", 1 for "no" and 2 for "cancel"; closing the
    // window reports the last button.
    match status.ok().and_then(|s| s.code()) {
        Some(0) => LoginChoice::Retry,
        Some(1) if allow_skip => LoginChoice::Skip,
        Some(_) => LoginChoice::Cancel,
        None => {
            // kdialog could not run at all, so there is nobody to ask.
            eprintln!("{TITLE}: {message}");
            LoginChoice::Cancel
        }
    }
}

pub fn error_dialog(message: &str) {
    let result = Command::new("kdialog")
        .args(["--error", message, "--title", TITLE])
        .status();
    if result.is_err() {
        eprintln!("{TITLE}: {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_geometry_follows_content() {
        // short list -> minimum size
        assert_eq!(list_geometry(&["a.mkv".to_string()]), "500x300");
        // 100 columns -> 100 * 9 + 120 wide; 10 rows -> 10 * 30 + 160 high
        let labels = vec!["x".repeat(100); 10];
        assert_eq!(list_geometry(&labels), "1020x460");
        // wide characters count double
        assert_eq!(list_geometry(&["あ".repeat(50)]), "1020x300");
        // huge lists are capped
        let labels = vec!["x".repeat(400); 200];
        assert_eq!(list_geometry(&labels), "1600x900");
    }

    #[test]
    fn login_failed_buttons() {
        assert_eq!(
            login_failed_args("boom", true),
            [
                "--warningyesnocancel",
                "boom",
                "--yes-label",
                "Retry login",
                "--no-label",
                "Continue without it",
                "--cancel-label",
                "Cancel",
                "--title",
                TITLE,
            ]
        );
        assert_eq!(
            login_failed_args("boom", false),
            [
                "--warningyesno",
                "boom",
                "--yes-label",
                "Retry login",
                "--no-label",
                "Cancel",
                "--title",
                TITLE,
            ]
        );
    }

    #[test]
    fn radiolist_marks_default_entry() {
        let labels = ["A".to_string(), "B".to_string()];
        let args = radiolist_args(&labels, 1);
        assert_eq!(
            args,
            [
                "--radiolist",
                "Where do you want to send this torrent?",
                "0",
                "A",
                "off",
                "1",
                "B",
                "on",
                "--title",
                TITLE,
            ]
        );
    }
}
