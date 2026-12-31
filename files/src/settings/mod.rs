//! What can be set about views and behaviour, and the readable file it is kept in.
//!
//! The settings page is built from [`OPTIONS`], so it names none of them itself. The file may be
//! edited by hand: comments and lines that mean nothing here stay as they are.

mod file;
mod folders;
mod tabs;

pub use file::Loaded;
pub use folders::{FolderView, Folders};
pub use tabs::{KeptTab, Tabs};

use std::collections::BTreeMap;

use crate::read::{Group, Sort};

/// A value that is one of a few, each with a word for the file and a few for the page.
pub trait Choice: Copy + PartialEq + 'static {
    const ALL: &'static [(Self, &'static str, &'static str)];

    fn word(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.1)
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().find(|one| one.1 == word).map(|one| one.0)
    }
}

/// An enum that is a [`Choice`], offered in the order written; the default is the one after
/// `starts`, else the first.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident $(starts $default:ident)? {
        $first:ident = $first_word:literal $first_said:literal,
        $($variant:ident = $word:literal $said:literal,)+
    }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $first,
            $($variant,)+
        }

        impl Default for $name {
            fn default() -> Self {
                [$($name::$default,)? $name::$first][0]
            }
        }

        impl Choice for $name {
            const ALL: &'static [($name, &'static str, &'static str)] = &[
                ($name::$first, $first_word, $first_said),
                $(($name::$variant, $word, $said),)+
            ];
        }
    };
}

choice!(View starts Grid {
    Details = "details" "Details",
    Compact = "compact" "Compact",
    Grid = "grid" "Grid",
    Gallery = "gallery" "Gallery",
    Columns = "columns" "Columns",
    Tree = "tree" "Tree",
});
choice!(GridSize starts Medium {
    Tiny = "tiny" "Tiny",
    Small = "small" "Small",
    Medium = "medium" "Medium",
    Large = "large" "Large",
    Huge = "huge" "Huge",
});
choice!(FolderPictures starts Local {
    Always = "always" "Always",
    Local = "local" "Only on this computer",
    Never = "never" "Never",
});
choice!(Rows starts Normal {
    Tight = "tight" "Tight",
    Normal = "normal" "Normal",
    Roomy = "roomy" "Roomy",
});
choice!(Preview {
    Off = "off" "Off",
    Right = "right" "Right",
    Below = "below" "Below",
});
choice!(Sizes {
    Decimal = "decimal" "1.2 MB",
    Binary = "binary" "1.2 MiB",
    Bytes = "bytes" "Bytes",
});
choice!(Dates {
    Friendly = "friendly" "Today 12:44",
    Full = "full" "In full",
    Ago = "ago" "How long ago",
});
choice!(Clicks {
    Two = "double" "Two clicks",
    One = "single" "One click",
});
choice!(OpenFiles {
    Here = "viewer" "In the viewer",
    Program = "program" "In their program",
});
choice!(Enter {
    Open = "open" "Open",
    Rename = "rename" "Rename",
});
choice!(Space {
    Preview = "preview" "Preview",
    Mark = "mark" "Mark",
});
choice!(Backspace {
    Up = "up" "Folder above",
    Back = "back" "Folder before",
});
choice!(Middle {
    Tab = "tab" "Open in a new tab",
    Open = "open" "Open",
    Nothing = "nothing" "Nothing",
});
choice!(Opens {
    Here = "here" "Here",
    Tab = "tab" "In a new tab",
});
choice!(Start {
    Here = "here" "Where it is started",
    Home = "home" "Home",
    Last = "last" "The last tabs",
    Folder = "folder" "A folder",
});
choice!(Drag {
    Disk = "disk" "Move on a disk, copy across",
    Ask = "ask" "Ask",
    Move = "move" "Move",
    Copy = "copy" "Copy",
});
choice!(DiskLook {
    Rings = "rings" "Rings",
    Blocks = "blocks" "Blocks",
    Graph = "graph" "Graph",
});
choice!(Keys {
    Files = "files" "files' own",
    Vi = "vi" "Like vi",
});

impl Choice for Group {
    const ALL: &'static [(Group, &'static str, &'static str)] = &[
        (Group::None, "none", "Not grouped"),
        (Group::Kind, "kind", "Kind"),
        (Group::Date, "date", "Date"),
        (Group::Size, "size", "Size"),
        (Group::Letter, "letter", "First letter"),
    ];
}

impl Choice for Sort {
    const ALL: &'static [(Sort, &'static str, &'static str)] = &[
        (Sort::Name, "name", "Name"),
        (Sort::Size, "size", "Size"),
        (Sort::Modified, "modified", "Date"),
        (Sort::Extension, "kind", "Kind"),
        (Sort::Accessed, "accessed", "Last read"),
        (Sort::Created, "created", "Made"),
        (Sort::Owner, "owner", "Owner"),
        (Sort::Mode, "permissions", "Permissions"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub view: View,
    pub grid_size: GridSize,
    pub rows: Rows,
    pub preview: Preview,
    /// The cells the preview's line was dragged to, beside the folder and under it. 0: none.
    pub preview_width: u32,
    pub preview_height: u32,
    /// The cells the line between two folders was dragged to, for the right one. 0: even.
    pub split_width: u32,
    pub cursor_details: bool,
    pub thumbnails: bool,
    /// In MB; larger files get no picture. 0: no limit.
    pub thumbnail_limit: u32,
    pub folder_pictures: FolderPictures,
    pub git: bool,
    pub grid_for_pictures: bool,
    pub sort: Sort,
    pub descending: bool,
    pub folders_first: bool,
    pub group: Group,
    pub hidden: bool,
    pub endings: bool,
    pub sizes: Sizes,
    pub dates: Dates,
    /// The columns after the name, in order, each `name` or `name:width`.
    pub columns: String,
    pub clicks: Clicks,
    pub files: OpenFiles,
    pub enter: Enter,
    pub space: Space,
    pub backspace: Backspace,
    pub middle: Middle,
    pub opens: Opens,
    pub start: Start,
    pub start_folder: String,
    pub ask_trash: bool,
    pub drag: Drag,
    pub split: bool,
    /// A link to a folder opens the folder it leads to, not one of the link's own name.
    pub follow_links: bool,
    pub keys: Keys,
    pub folder_views: bool,
    /// The picture of disk use last taken.
    pub disk_look: DiskLook,
    /// The levels below the folder that its graph shows. 0: all.
    pub disk_levels: u32,
    /// Keys of one's own, by the command's name: `key.rename = f2`.
    pub bound: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            view: View::default(),
            grid_size: GridSize::default(),
            rows: Rows::default(),
            preview: Preview::default(),
            preview_width: 0,
            preview_height: 0,
            split_width: 0,
            cursor_details: true,
            thumbnails: true,
            thumbnail_limit: 100,
            folder_pictures: FolderPictures::default(),
            git: true,
            grid_for_pictures: false,
            sort: Sort::Name,
            descending: false,
            folders_first: true,
            group: Group::default(),
            hidden: false,
            endings: true,
            sizes: Sizes::default(),
            dates: Dates::default(),
            columns: "size,modified,kind".to_owned(),
            clicks: Clicks::default(),
            files: OpenFiles::default(),
            enter: Enter::default(),
            space: Space::default(),
            backspace: Backspace::default(),
            middle: Middle::default(),
            opens: Opens::default(),
            start: Start::default(),
            start_folder: String::new(),
            ask_trash: false,
            drag: Drag::default(),
            split: false,
            follow_links: false,
            keys: Keys::default(),
            folder_views: true,
            disk_look: DiskLook::default(),
            disk_levels: crate::usage::DEPTH,
            bound: BTreeMap::new(),
        }
    }
}

/// What a setting's value can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Values {
    /// `on` or `off`.
    Switch,
    /// Word for the file, words for the page.
    Choice(Vec<(&'static str, &'static str)>),
    Number,
    Text,
}

/// One setting, as the page shows it and the file holds it.
pub struct Setting {
    /// Its name in the file.
    pub name: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub values: fn() -> Values,
    pub get: fn(&Settings) -> String,
    /// False, and nothing changed, for a value it can't have.
    pub set: fn(&mut Settings, &str) -> bool,
}

impl Setting {
    pub fn reset(&self, settings: &mut Settings) {
        (self.set)(settings, &(self.get)(&Settings::default()));
    }
}

fn words<T: Choice>() -> Values {
    Values::Choice(T::ALL.iter().map(|one| (one.1, one.2)).collect())
}

fn put<T>(into: &mut T, value: Option<T>) -> bool {
    value.map(|value| *into = value).is_some()
}

fn switch(word: &str) -> Option<bool> {
    match word {
        "on" | "yes" | "true" => Some(true),
        "off" | "no" | "false" => Some(false),
        _ => None,
    }
}

macro_rules! setting {
    (choice $group:literal, $name:literal, $title:literal, $field:ident: $type:ty) => {
        Setting {
            name: $name,
            group: $group,
            title: $title,
            values: words::<$type>,
            get: |s| s.$field.word().to_owned(),
            set: |s, word| put(&mut s.$field, <$type>::from_word(word)),
        }
    };
    (switch $group:literal, $name:literal, $title:literal, $field:ident) => {
        Setting {
            name: $name,
            group: $group,
            title: $title,
            values: || Values::Switch,
            get: |s| if s.$field { "on" } else { "off" }.to_owned(),
            set: |s, word| put(&mut s.$field, switch(word)),
        }
    };
}

pub const OPTIONS: &[Setting] = &[
    setting!(choice "Views", "view", "View", view: View),
    setting!(choice "Views", "grid-size", "Size in the grid", grid_size: GridSize),
    setting!(choice "Views", "rows", "Row height", rows: Rows),
    setting!(choice "Views", "preview", "Preview", preview: Preview),
    // set by the preview's line, so the page has no row for them
    Setting {
        name: "preview-width",
        group: "",
        title: "",
        values: || Values::Number,
        get: |s| s.preview_width.to_string(),
        set: |s, word| put(&mut s.preview_width, word.parse().ok()),
    },
    Setting {
        name: "preview-height",
        group: "",
        title: "",
        values: || Values::Number,
        get: |s| s.preview_height.to_string(),
        set: |s, word| put(&mut s.preview_height, word.parse().ok()),
    },
    Setting {
        name: "split-width",
        group: "",
        title: "",
        values: || Values::Number,
        get: |s| s.split_width.to_string(),
        set: |s, word| put(&mut s.split_width, word.parse().ok()),
    },
    setting!(choice "Views", "disk-look", "Disk use", disk_look: DiskLook),
    Setting {
        name: "disk-levels",
        group: "Views",
        title: "Disk use graph: levels shown (0: all)",
        values: || Values::Number,
        get: |s| s.disk_levels.to_string(),
        set: |s, word| put(&mut s.disk_levels, word.parse().ok()),
    },
    setting!(switch "Views", "cursor-details", "Details of the file under the cursor", cursor_details),
    setting!(switch "Views", "thumbnails", "Thumbnails", thumbnails),
    Setting {
        name: "thumbnail-limit",
        group: "Views",
        title: "No thumbnail for files over (MB, 0: no limit)",
        values: || Values::Number,
        get: |s| s.thumbnail_limit.to_string(),
        set: |s, word| put(&mut s.thumbnail_limit, word.parse().ok()),
    },
    setting!(choice "Views", "folder-pictures", "Pictures in folders", folder_pictures: FolderPictures),
    setting!(switch "Views", "git", "Git state", git),
    setting!(switch "Views", "grid-for-pictures", "Grid for folders of pictures, whatever the view", grid_for_pictures),
    setting!(switch "Views", "folder-views", "Each folder keeps its own view", folder_views),
    setting!(choice "List", "sort", "Sort by", sort: Sort),
    setting!(switch "List", "descending", "Sort backwards", descending),
    setting!(switch "List", "folders-first", "Folders first", folders_first),
    setting!(choice "List", "group", "Groups", group: Group),
    setting!(switch "List", "hidden", "Hidden files", hidden),
    setting!(switch "List", "endings", "Endings of names (.jpg, .pdf)", endings),
    setting!(choice "List", "sizes", "Sizes", sizes: Sizes),
    setting!(choice "List", "dates", "Dates", dates: Dates),
    Setting {
        name: "columns",
        group: "Columns",
        title: "Columns",
        values: || Values::Text,
        get: |s| s.columns.clone(),
        set: |s, word| put(&mut s.columns, Some(word.to_owned())),
    },
    setting!(choice "Behaviour", "open", "Open with", clicks: Clicks),
    setting!(choice "Behaviour", "files", "Open files", files: OpenFiles),
    setting!(choice "Behaviour", "enter", "Enter", enter: Enter),
    setting!(choice "Behaviour", "space", "Space", space: Space),
    setting!(choice "Behaviour", "backspace", "Backspace", backspace: Backspace),
    setting!(choice "Behaviour", "middle-click", "Middle click", middle: Middle),
    setting!(choice "Behaviour", "folders", "Open folders", opens: Opens),
    setting!(choice "Behaviour", "start", "Start in", start: Start),
    Setting {
        name: "start-folder",
        group: "Behaviour",
        title: "Folder to start in",
        values: || Values::Text,
        get: |s| s.start_folder.clone(),
        set: |s, word| put(&mut s.start_folder, Some(word.to_owned())),
    },
    setting!(switch "Behaviour", "ask-trash", "Ask before moving to the trash", ask_trash),
    setting!(choice "Behaviour", "drag", "Dragging", drag: Drag),
    setting!(switch "Behaviour", "split", "Two folders side by side", split),
    setting!(switch "Behaviour", "follow-links", "Links to folders open where they lead", follow_links),
    setting!(choice "Behaviour", "keys", "Keys", keys: Keys),
];
