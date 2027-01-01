//! What a press on the panel does, and the bytes of a target that say so.

use super::*;

/// What a press on the panel does (per-monitor ones act on the selected
/// monitor's tab).
///
/// Kind-byte ranges reserved for the niri pages — each page's acts stay in
/// its range as `code`/`from_code` grow with them: Monitors 30–39, Keybinds
/// 40–49, Autostart 50–59, Input 60–69, Effects 70–79, Layout 80–89.
/// Existing kinds 0–25 are unchanged; Nav stays 24.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Show monitor k's settings.
    Tab(u8),
    Scale(u8),
    BarNp,
    BarWs,
    BarClock,
    /// The clock pill's behaviour (always / autohide / dodge).
    ClockMode(u8),
    /// Reserve the bar's space (windows tile below it).
    Reserve,
    DockOn,
    DockEdge(u8),
    DockMode(u8),
    /// Reserve the dock's space.
    DockReserve,
    /// The launcher's icon is on the docks (140).
    DockLauncher,
    /// Its size (141–143). A width of 0: as its icons need.
    DockHeight(u8),
    DockIcons(u8),
    DockWidth(u8),
    /// How the dock looks: index into `DockLook::ALL` (128).
    DockLook(u8),
    BarLook(u8),
    Colours,
    Wallpapers,
    /// The border round everything, by its style.
    Border(u8),
    /// And how wide it is.
    BorderWidth(u8),
    /// Drop shadows under them.
    Shadow,
    /// Frame-rate cap: index into `N::FPS_CHOICES`.
    Fps(u8),
    /// Frost the bar family where the compositor blurs.
    FrostOnBlur,
    /// Lock after idle: index into `idle::LOCK_CHOICES`.
    LockAfter(u8),
    /// Screens off after the lock: index into `idle::OFF_CHOICES`.
    ScreensOff(u8),
    /// The bar's style on this monitor (`BAR_STYLES`).
    BarStyle(u8),
    /// The screen's edge that it is at: index into `Edge::ALL`.
    BarEdge(u8),
    /// Show monitor k's page p (the sidebar).
    Nav(u8, u8),
    /// Another page, from a row that says where something is.
    Page(u8),
    /// The shortcuts, or back from them (144).
    Keys,
    /// Dragged applets snap (edges, the bar, each other).
    Snap,
    /// Frosting everywhere: off / accents / everything (contents).
    Frost(u8),
    /// How many accents are in use.
    Accents(u8),
    /// Monitors page (kinds 30–39): drag monitor k on the canvas.
    MonDrag(u8),
    /// Resolution/refresh: 0 = auto, else mode index + 1.
    MonMode(u8),
    /// niri output scale: index into the page's choices.
    MonScale(u8),
    /// Output transform: index into the page's choices.
    MonTransform(u8),
    /// Enable / disable the selected output.
    MonOn,
    /// Persist the arrangement to host.kdl.
    MonApply,
    /// Revert the live preview.
    MonCancel,
    /// Re-read niri's outputs.
    MonRefresh,
    // ---- Keybinds page (kind bytes 40–49) ----
    /// Add a new bind (opens the edit form).
    KbAdd,
    /// Select/bind row `a` in the filtered list (opens its edit form).
    KbSelect(u8),
    /// Delete the bind being edited.
    KbDelete,
    /// Record a key combo (starts key capture).
    KbRecord,
    /// Save the edit form to settings.kdl.
    KbSave,
    /// Cancel the edit form.
    KbCancel,
    /// Set the action to catalog index `a`.
    KbAction(u8),
    /// Focus text field `a` (0 search, 1 command, 2 argument, 3 cooldown).
    KbField(u8),
    /// Toggle the bind's `repeat` option.
    KbRepeat,
    /// Toggle the bind's `allow-when-locked` option.
    KbLocked,
    // ---- Effects page (kind bytes 70–79) ----
    /// Toggle blur on/off.
    EffBlur,
    /// Blur passes: index into the page's choices.
    EffPasses(u8),
    /// Blur offset: index into the page's choices.
    EffOffset(u8),
    /// Blur noise: index into the page's choices.
    EffNoise(u8),
    /// Blur saturation: index into the page's choices.
    EffSat(u8),
    /// Active-window opacity: index into the page's choices.
    EffOpActive(u8),
    /// Inactive-window opacity: index into the page's choices.
    EffOpInactive(u8),
    /// Corner radius: index into the page's choices.
    EffRadius(u8),
    /// Add the typed app-id exclusion.
    EffExclAdd,
    /// Remove exclusion `a`.
    EffExclRemove(u8),
    // ---- Layout page (kind bytes 80–89) ----
    /// Gaps: index into the page's choices.
    LayGaps(u8),
    /// Default column width: index into the page's choices (0 = auto).
    LayDefault(u8),
    /// Add the typed preset proportion.
    LayPresetAdd,
    /// Remove preset width `a`.
    LayPresetRemove(u8),
    // ---- the night light (kind bytes 26–29) ----
    Night,
    /// The warmth slider.
    NightWarmth,
    /// The schedule: `a` 0 on or off, 1 from, 2 until; `b` 0 earlier, 1 later.
    NightHours(u8, u8),
    /// Monitor `k` has it, or not.
    NightHere(u8),
    // ---- xic's settings (kind bytes 90–92) ----
    /// Step setting `a` down (`b` 0) or up.
    XicStep(u8, u8),
    /// Give setting `a` its choice `b`.
    XicChoose(u8, u8),
    /// Put setting `a` back to its default.
    XicReset(u8),
    // ---- the Bar page's size and parts (kind bytes 93–100) ----
    BarDate,
    /// Its width, height and icons: index into `bar::size`'s choices.
    BarWidth(u8),
    BarHeight(u8),
    BarZoom(u8),
    /// Part `a` (of `Part::ALL`): shown, with its text, and dragged about.
    PartShown(u8),
    PartText(u8),
    PartMove(u8),
    /// All of them as they usually are.
    PartsUsual,
    // ---- the panel itself (kind bytes 101–103) ----
    /// The field to look for a setting in, and the `k`th that was found.
    Find,
    Found(u8),
    Close,
    /// What is chosen on the page here is to hold for all monitors (104).
    Everywhere,
    // ---- the page of the launcher, the picker and xlip (105–113) ----
    /// Panel `a` (of `Which::ALL`): its place, whether it is off the edge
    /// there, and opening it to see.
    PanelPlace(u8, u8),
    PanelOff(u8),
    PanelTry(u8),
    /// Each an index into what there is.
    AppsLook(u8),
    AppsRows(u8),
    /// The power icons in the launcher.
    AppsPower,
    WallsLook(u8),
    Arrives(u8),
    ClipsLook(u8),
    Mirrored,
    // ---- more of what xic's settings can be (114–117) ----
    /// The slider of setting `a`.
    XicSlide(u8),
    /// Its colour `b`, and the width `b` that is one of its.
    XicColour(u8, u8),
    XicWidth(u8, u8),
    /// Record its key.
    XicKey(u8),
    /// A fullscreen window has the night light too (118).
    NightFull,
    // ---- the Screens page on xic (119–127) ----
    /// Drag screen `k`.
    ScreenDrag(u8),
    ScreenPrimary,
    /// Its scale: index into `place::SCALES`.
    ScreenScale(u8),
    /// Bring workspace `k` to it.
    ScreenWs(u8),
    /// An empty workspace opens on its own screen (0) or the user's (1).
    ScreenWsFree(u8),
    ScreensReset,
    /// Its size and its rate: which of those offered.
    ScreenSize(u8),
    ScreenRate(u8),
    /// The one tried stays, or goes back.
    ScreenKeep,
    ScreenBack,
    // ---- the folder of the wallpapers (129–134) ----
    /// Look for another one, or no longer.
    FolderChange,
    /// The field its path is typed in.
    FolderField,
    /// Go to the one around it, to the usual one, into the `k`th listed.
    FolderUp,
    FolderUsual,
    FolderInto(u8),
    FolderUse,
    // ---- the languages of the keyboard (135–139) ----
    /// Look for another one, or no longer.
    LanguageAdd,
    /// The field its name is typed in, and the `k`th found.
    LanguageField,
    LanguageTake(u8),
    /// The `k`th chosen: one place up, and away.
    LanguageUp(u8),
    LanguageRemove(u8),
    // ---- the Shortcuts page (148–151) ----
    /// The `k`th line that can be changed, and one of the keys of the one that
    /// is being changed.
    KeyLine(u8),
    KeySlot(u8),
    /// What there is to do with it: index into `shortcuts::Do::ALL`.
    KeyDo(u8),
    /// The `k`th found to have a key for.
    KeyPick(u8),
    // ---- Autostart page (kind bytes 50–59) ----
    /// Select entry `k` in the list.
    AsSelect(u8),
    /// Add a new managed entry.
    AsAdd,
    /// Edit the selected managed entry.
    AsEdit,
    /// Remove the selected managed entry.
    AsRemove,
    /// Enable / disable the selected managed entry.
    AsToggle,
    /// Commit the command editor.
    AsSave,
    /// Cancel the command editor.
    AsCancel,
    /// Re-read the sources.
    AsRefresh,
    // ---- the Default apps page (kind bytes 152 and 153) ----
    /// Shows what default `a` can be, or no longer.
    DefaultOpen(u8),
    /// It is to be the one numbered `b`.
    DefaultTake(u8, u8),
    // ---- the Clipboard page (kind byte 155) ----
    /// Nothing is kept of what is copied in the `k`th program, or again.
    CopiesFrom(u8),
    // ---- Input page (kind byte 60; `a` = control, `b` = value) ----
    /// Input / cursor control `a` with value `b`.
    Input(u8, u8),
}

impl Act {
    pub fn code(self) -> (u8, u8, u8) {
        match self {
            Act::Tab(k) => (0, k, 0),
            Act::Scale(s) => (1, s, 0),
            Act::BarNp => (2, 0, 0),
            Act::BarClock => (3, 0, 0),
            Act::ClockMode(m) => (4, m, 0),
            Act::Reserve => (5, 0, 0),
            Act::DockOn => (6, 0, 0),
            Act::DockEdge(e) => (7, e, 0),
            Act::DockMode(m) => (8, m, 0),
            Act::DockReserve => (9, 0, 0),
            Act::DockLook(l) => (128, l, 0),
            Act::DockLauncher => (140, 0, 0),
            Act::DockHeight(k) => (141, k, 0),
            Act::DockIcons(k) => (142, k, 0),
            Act::DockWidth(k) => (143, k, 0),
            Act::Keys => (144, 0, 0),
            Act::BarLook(l) => (10, l, 0),
            Act::Colours => (11, 0, 0),
            Act::Wallpapers => (12, 0, 0),
            Act::BarWs => (13, 0, 0),
            Act::Border(s) => (14, s, 0),
            Act::Shadow => (15, 0, 0),
            Act::BorderWidth(w) => (16, w, 0),
            Act::Fps(k) => (17, k, 0),
            Act::LockAfter(k) => (19, k, 0),
            Act::ScreensOff(k) => (20, k, 0),
            Act::BarStyle(s) => (21, s, 0),
            Act::BarEdge(e) => (145, e, 0),
            Act::Nav(k, p) => (24, k, p),
            Act::Page(p) => (18, p, 0),
            Act::Snap => (25, 0, 0),
            Act::FrostOnBlur => (23, 0, 0),
            Act::Night => (26, 0, 0),
            Act::NightWarmth => (27, 0, 0),
            Act::NightHours(a, b) => (28, a, b),
            Act::NightHere(k) => (29, k, 0),
            Act::Frost(k) => (22, k, 0),
            Act::Accents(n) => (154, n, 0),
            Act::MonDrag(k) => (30, k, 0),
            Act::MonMode(c) => (32, c, 0),
            Act::MonScale(k) => (33, k, 0),
            Act::MonTransform(k) => (34, k, 0),
            Act::MonOn => (35, 0, 0),
            Act::MonApply => (36, 0, 0),
            Act::MonCancel => (37, 0, 0),
            Act::MonRefresh => (38, 0, 0),
            Act::KbAdd => (40, 0, 0),
            Act::KbSelect(i) => (41, i, 0),
            Act::KbDelete => (42, 0, 0),
            Act::KbRecord => (43, 0, 0),
            Act::KbSave => (44, 0, 0),
            Act::KbCancel => (45, 0, 0),
            Act::KbAction(a) => (46, a, 0),
            Act::KbField(f) => (47, f, 0),
            Act::KbRepeat => (48, 0, 0),
            Act::KbLocked => (49, 0, 0),
            Act::EffBlur => (70, 0, 0),
            Act::EffPasses(i) => (71, i, 0),
            Act::EffOffset(i) => (72, i, 0),
            Act::EffNoise(i) => (73, i, 0),
            Act::EffSat(i) => (74, i, 0),
            Act::EffOpActive(i) => (75, i, 0),
            Act::EffOpInactive(i) => (76, i, 0),
            Act::EffRadius(i) => (77, i, 0),
            Act::EffExclAdd => (78, 0, 0),
            Act::EffExclRemove(i) => (79, i, 0),
            Act::LayGaps(i) => (80, i, 0),
            Act::LayDefault(i) => (81, i, 0),
            Act::LayPresetAdd => (82, 0, 0),
            Act::LayPresetRemove(i) => (83, i, 0),
            Act::XicStep(i, up) => (90, i, up),
            Act::XicChoose(i, k) => (91, i, k),
            Act::XicReset(i) => (92, i, 0),
            Act::BarDate => (93, 0, 0),
            Act::BarWidth(k) => (94, k, 0),
            Act::BarHeight(k) => (95, k, 0),
            Act::BarZoom(k) => (96, k, 0),
            Act::PartShown(p) => (97, p, 0),
            Act::PartText(p) => (98, p, 0),
            Act::PartMove(p) => (99, p, 0),
            Act::PartsUsual => (100, 0, 0),
            Act::Find => (101, 0, 0),
            Act::Found(k) => (102, k, 0),
            Act::Close => (103, 0, 0),
            Act::Everywhere => (104, 0, 0),
            Act::PanelPlace(p, k) => (105, p, k),
            Act::PanelOff(p) => (106, p, 0),
            Act::PanelTry(p) => (107, p, 0),
            Act::AppsLook(k) => (108, k, 0),
            Act::AppsRows(k) => (109, k, 0),
            Act::WallsLook(k) => (110, k, 0),
            Act::Arrives(k) => (111, k, 0),
            Act::ClipsLook(k) => (112, k, 0),
            Act::Mirrored => (113, 0, 0),
            Act::XicSlide(i) => (114, i, 0),
            Act::XicColour(i, k) => (115, i, k),
            Act::XicWidth(i, k) => (116, i, k),
            Act::XicKey(i) => (117, i, 0),
            Act::NightFull => (118, 0, 0),
            Act::ScreenDrag(k) => (119, k, 0),
            Act::ScreenPrimary => (120, 0, 0),
            Act::ScreenScale(k) => (121, k, 0),
            Act::ScreenWs(k) => (122, k, 0),
            Act::ScreensReset => (123, 0, 0),
            Act::ScreenWsFree(on) => (146, on, 0),
            Act::AppsPower => (147, 0, 0),
            Act::KeyLine(k) => (148, k, 0),
            Act::KeySlot(k) => (149, k, 0),
            Act::KeyDo(what) => (150, what, 0),
            Act::KeyPick(k) => (151, k, 0),
            Act::ScreenSize(k) => (124, k, 0),
            Act::ScreenRate(k) => (125, k, 0),
            Act::ScreenKeep => (126, 0, 0),
            Act::ScreenBack => (127, 0, 0),
            Act::FolderChange => (129, 0, 0),
            Act::FolderField => (130, 0, 0),
            Act::FolderUp => (131, 0, 0),
            Act::FolderUsual => (132, 0, 0),
            Act::FolderInto(k) => (133, k, 0),
            Act::FolderUse => (134, 0, 0),
            Act::LanguageAdd => (135, 0, 0),
            Act::LanguageField => (136, 0, 0),
            Act::LanguageTake(k) => (137, k, 0),
            Act::LanguageUp(k) => (138, k, 0),
            Act::LanguageRemove(k) => (139, k, 0),
            Act::AsSelect(k) => (50, k, 0),
            Act::AsAdd => (51, 0, 0),
            Act::AsEdit => (52, 0, 0),
            Act::AsRemove => (53, 0, 0),
            Act::AsToggle => (54, 0, 0),
            Act::AsSave => (55, 0, 0),
            Act::AsCancel => (56, 0, 0),
            Act::AsRefresh => (57, 0, 0),
            Act::DefaultOpen(k) => (152, k, 0),
            Act::DefaultTake(k, n) => (153, k, n),
            Act::CopiesFrom(k) => (155, k, 0),
            Act::Input(a, b) => (60, a, b),
        }
    }
    pub fn from_code((k, a, b): (u8, u8, u8)) -> Option<Act> {
        Some(match k {
            0 => Act::Tab(a),
            1 => Act::Scale(a),
            2 => Act::BarNp,
            3 => Act::BarClock,
            4 => Act::ClockMode(a),
            5 => Act::Reserve,
            6 => Act::DockOn,
            7 => Act::DockEdge(a),
            8 => Act::DockMode(a),
            9 => Act::DockReserve,
            10 => Act::BarLook(a),
            11 => Act::Colours,
            12 => Act::Wallpapers,
            13 => Act::BarWs,
            14 => Act::Border(a),
            15 => Act::Shadow,
            16 => Act::BorderWidth(a),
            17 => Act::Fps(a),
            19 => Act::LockAfter(a),
            20 => Act::ScreensOff(a),
            21 => Act::BarStyle(a),
            24 => Act::Nav(a, b),
            18 => Act::Page(a),
            25 => Act::Snap,
            23 => Act::FrostOnBlur,
            26 => Act::Night,
            27 => Act::NightWarmth,
            28 => Act::NightHours(a, b),
            29 => Act::NightHere(a),
            22 => Act::Frost(a),
            154 => Act::Accents(a),
            30 => Act::MonDrag(a),
            32 => Act::MonMode(a),
            33 => Act::MonScale(a),
            34 => Act::MonTransform(a),
            35 => Act::MonOn,
            36 => Act::MonApply,
            37 => Act::MonCancel,
            38 => Act::MonRefresh,
            40 => Act::KbAdd,
            41 => Act::KbSelect(a),
            42 => Act::KbDelete,
            43 => Act::KbRecord,
            44 => Act::KbSave,
            45 => Act::KbCancel,
            46 => Act::KbAction(a),
            47 => Act::KbField(a),
            48 => Act::KbRepeat,
            49 => Act::KbLocked,
            50 => Act::AsSelect(a),
            51 => Act::AsAdd,
            52 => Act::AsEdit,
            53 => Act::AsRemove,
            54 => Act::AsToggle,
            55 => Act::AsSave,
            56 => Act::AsCancel,
            57 => Act::AsRefresh,
            60 => Act::Input(a, b),
            70 => Act::EffBlur,
            71 => Act::EffPasses(a),
            72 => Act::EffOffset(a),
            73 => Act::EffNoise(a),
            74 => Act::EffSat(a),
            75 => Act::EffOpActive(a),
            76 => Act::EffOpInactive(a),
            77 => Act::EffRadius(a),
            78 => Act::EffExclAdd,
            79 => Act::EffExclRemove(a),
            80 => Act::LayGaps(a),
            81 => Act::LayDefault(a),
            82 => Act::LayPresetAdd,
            83 => Act::LayPresetRemove(a),
            90 => Act::XicStep(a, b),
            91 => Act::XicChoose(a, b),
            92 => Act::XicReset(a),
            93 => Act::BarDate,
            94 => Act::BarWidth(a),
            95 => Act::BarHeight(a),
            96 => Act::BarZoom(a),
            97 => Act::PartShown(a),
            98 => Act::PartText(a),
            99 => Act::PartMove(a),
            100 => Act::PartsUsual,
            101 => Act::Find,
            102 => Act::Found(a),
            103 => Act::Close,
            104 => Act::Everywhere,
            105 => Act::PanelPlace(a, b),
            106 => Act::PanelOff(a),
            107 => Act::PanelTry(a),
            108 => Act::AppsLook(a),
            109 => Act::AppsRows(a),
            110 => Act::WallsLook(a),
            111 => Act::Arrives(a),
            112 => Act::ClipsLook(a),
            113 => Act::Mirrored,
            114 => Act::XicSlide(a),
            115 => Act::XicColour(a, b),
            116 => Act::XicWidth(a, b),
            117 => Act::XicKey(a),
            118 => Act::NightFull,
            119 => Act::ScreenDrag(a),
            120 => Act::ScreenPrimary,
            121 => Act::ScreenScale(a),
            122 => Act::ScreenWs(a),
            123 => Act::ScreensReset,
            124 => Act::ScreenSize(a),
            125 => Act::ScreenRate(a),
            126 => Act::ScreenKeep,
            127 => Act::ScreenBack,
            128 => Act::DockLook(a),
            129 => Act::FolderChange,
            130 => Act::FolderField,
            131 => Act::FolderUp,
            132 => Act::FolderUsual,
            133 => Act::FolderInto(a),
            134 => Act::FolderUse,
            135 => Act::LanguageAdd,
            136 => Act::LanguageField,
            137 => Act::LanguageTake(a),
            138 => Act::LanguageUp(a),
            139 => Act::LanguageRemove(a),
            140 => Act::DockLauncher,
            141 => Act::DockHeight(a),
            142 => Act::DockIcons(a),
            143 => Act::DockWidth(a),
            144 => Act::Keys,
            145 => Act::BarEdge(a),
            146 => Act::ScreenWsFree(a),
            147 => Act::AppsPower,
            148 => Act::KeyLine(a),
            149 => Act::KeySlot(a),
            150 => Act::KeyDo(a),
            151 => Act::KeyPick(a),
            152 => Act::DefaultOpen(a),
            153 => Act::DefaultTake(a, b),
            155 => Act::CopiesFrom(a),
            _ => return None,
        })
    }
    pub fn target(self) -> Target {
        let (k, a, b) = self.code();
        Target::Setting(k, a, b)
    }
}
