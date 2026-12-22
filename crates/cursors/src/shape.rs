use serde::{Deserialize, Serialize};

/// What the pointer means right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Arrow,
    Hand,
    Text,
    VerticalText,
    Grab,
    Grabbing,
    /// Left and right.
    ResizeH,
    /// Up and down.
    ResizeV,
    /// Top left to bottom right.
    ResizeFall,
    /// Bottom left to top right.
    ResizeRise,
    Column,
    Row,
    Move,
    Cross,
    Forbidden,
    Wait,
    Progress,
    Help,
    Menu,
    Copy,
    Link,
    ZoomIn,
    ZoomOut,
}

use Shape::*;

impl Shape {
    pub const ALL: [Self; 23] = [
        Arrow, Hand, Text, VerticalText, Grab, Grabbing, ResizeH, ResizeV, ResizeFall, ResizeRise, Column, Row, Move, Cross, Forbidden, Wait,
        Progress, Help, Menu, Copy, Link, ZoomIn, ZoomOut,
    ];

    /// Names of theme files for this shape: first those of web browsers, then
    /// the old X11 ones. Some themes use one picture for several shapes, and
    /// then the first shape in the list above wins.
    pub(crate) fn names(self) -> &'static [&'static str] {
        match self {
            Arrow => &["default", "left_ptr", "arrow", "top_left_arrow"],
            Hand => &["pointer", "hand2", "pointing_hand", "hand"],
            Text => &["text", "xterm", "ibeam"],
            VerticalText => &["vertical-text"],
            Grab => &["grab", "openhand", "hand1"],
            Grabbing => &["grabbing", "closedhand", "dnd-none"],
            ResizeH => &["ew-resize", "sb_h_double_arrow", "h_double_arrow", "size_hor", "e-resize", "w-resize", "left_side", "right_side"],
            ResizeV => &["ns-resize", "sb_v_double_arrow", "v_double_arrow", "size_ver", "n-resize", "s-resize", "top_side", "bottom_side"],
            ResizeFall => &["nwse-resize", "bd_double_arrow", "size_fdiag", "nw-resize", "se-resize", "top_left_corner", "bottom_right_corner"],
            ResizeRise => &["nesw-resize", "fd_double_arrow", "size_bdiag", "ne-resize", "sw-resize", "top_right_corner", "bottom_left_corner"],
            Column => &["col-resize", "split_h"],
            Row => &["row-resize", "split_v"],
            Move => &["move", "all-scroll", "fleur", "size_all", "dnd-move"],
            Cross => &["crosshair", "cross", "tcross", "cell", "plus"],
            Forbidden => &["not-allowed", "no-drop", "forbidden", "crossed_circle", "circle", "dnd-no-drop"],
            Wait => &["wait", "watch"],
            Progress => &["progress", "left_ptr_watch", "half-busy"],
            Help => &["help", "question_arrow", "left_ptr_help", "whats_this", "dnd-ask"],
            Menu => &["context-menu"],
            Copy => &["copy", "dnd-copy"],
            Link => &["alias", "link", "dnd-link"],
            ZoomIn => &["zoom-in"],
            ZoomOut => &["zoom-out"],
        }
    }
}
