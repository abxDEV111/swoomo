//! U8. The texts of the window with all projects, and those about renaming a project
//! and throwing it away, which the editor and the bar show as well.

use super::words;

words! { Projects {
    // The row at the top.
    title: "Projects",
    search: "Search",
    clear: "Clear the search",
    /// Stands before what they are sorted by.
    sort: "Sort:",
    newest: "Newest",
    by_name: "Name",
    longest: "Longest",
    largest: "Largest",
    cards: "Cards",
    list: "List",

    // The projects.
    name: "Name",
    date: "Date",
    length: "Length",
    size: "Size",
    more(name: &str): format!("More: {name}"),
    rename: "Rename",
    to_trash: "Move to the trash",
    delete_key: "Delete",
    from_computer: "A video from your computer",
    is_open(name: &str): format!("“{name}” is already open in another window."),
    empty: "Your recordings will show up here.",
    nothing_found: "No project has a name like this.",
    count(n: usize): if n == 1 { "1 project".into() } else { format!("{n} projects") },

    // Renaming.
    rename_this(name: &str): format!("Rename “{name}”"),
    new_name: "New name",
    taken(name: &str): format!("There is already something called “{name}”. Choose another name."),
    bad_name: "This name does not work. It must not be empty or very long, begin with a point, or have a slash in it.",
    in_use(name: &str): format!("“{name}” is open in another window of Swoomo. Close it there first."),
    failed(name: &str, why: &str): format!("Nothing has changed with “{name}”: {why}"),

    // The trash.
    in_trash(name: &str): format!("“{name}” is in the trash."),
    undo: "Undo",
    gone(name: &str): format!("“{name}” is deleted."),
    trash_recording: "Move this recording to the trash?",
    trash_video: "Move this project to the trash?",
    no_trash: "There is no trash here, so it would be gone for good.",
} }
