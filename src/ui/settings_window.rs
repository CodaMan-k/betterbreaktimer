use crate::settings::{
    format_hm, format_hms, parse_hm, parse_hms, DayOfWeek, NotificationType, Settings, SoundType,
    TrayTextMode, WorkingHoursRange,
};
use crate::system::dispatch_to_main;
use crate::ui::{
    attach_control_action, hex_from_ns_color, make_bold_label, make_button, make_card_box,
    make_label, make_secondary_label, ns_color_from_hex, ActionHandler, FlippedView,
    TextChangeDelegate,
};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSApplication, NSBackingStoreType, NSBezelStyle, NSBorderType, NSBox,
    NSButton, NSColor, NSColorWell, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSPopUpButton, NSScrollView, NSSlider, NSSwitch, NSTabView, NSTabViewItem, NSTextAlignment,
    NSTextField, NSTextFieldDelegate, NSTextView, NSTextViewDelegate, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum SettingsUiEvent {
    SaveSettings(Settings),
    PreviewSound { sound: SoundType, volume: f32 },
    WelcomeDismissed,
}

struct TabContainers {
    breaks_scroll: Retained<NSScrollView>,
    breaks_doc: Retained<FlippedView>,
    hours_scroll: Retained<NSScrollView>,
    hours_doc: Retained<FlippedView>,
    custom_scroll: Retained<NSScrollView>,
    custom_doc: Retained<FlippedView>,
    system_scroll: Retained<NSScrollView>,
    system_doc: Retained<FlippedView>,
}

struct LiveInputs {
    title_field: Option<Retained<NSTextField>>,
    message_view: Option<Retained<NSTextView>>,
    freq_field: Option<Retained<NSTextField>>,
    length_field: Option<Retained<NSTextField>>,
    idle_length_field: Option<Retained<NSTextField>>,
    postpone_length_field: Option<Retained<NSTextField>>,
    range_fields: Vec<(DayOfWeek, usize, Retained<NSTextField>, Retained<NSTextField>)>,
    volume_label: Option<Retained<NSTextField>>,
    opacity_label: Option<Retained<NSTextField>>,
    preview_button: Option<Retained<NSButton>>,
    theme_card: Option<Retained<NSBox>>,
    theme_labels: Vec<Retained<NSTextField>>,
    prim_hex_label: Option<Retained<NSTextField>>,
    text_hex_label: Option<Retained<NSTextField>>,
    prim_well: Option<Retained<NSColorWell>>,
    text_well: Option<Retained<NSColorWell>>,
}

impl LiveInputs {
    fn empty() -> Self {
        Self {
            title_field: None,
            message_view: None,
            freq_field: None,
            length_field: None,
            idle_length_field: None,
            postpone_length_field: None,
            range_fields: Vec::new(),
            volume_label: None,
            opacity_label: None,
            preview_button: None,
            theme_card: None,
            theme_labels: Vec::new(),
            prim_hex_label: None,
            text_hex_label: None,
            prim_well: None,
            text_well: None,
        }
    }
}

struct SettingsUiState {
    mtm: MainThreadMarker,
    wake_fn: extern "C" fn(*mut c_void),
    window: Retained<NSWindow>,
    saved: Settings,
    draft: Settings,
    has_invalid_inputs: bool,
    chrome_handlers: Vec<Retained<ActionHandler>>,
    tab_handlers: Vec<Retained<ActionHandler>>,
    text_delegate: Option<Retained<TextChangeDelegate>>,
    tabs: Option<TabContainers>,
    inputs: LiveInputs,
    save_button: Option<Retained<NSButton>>,
    saved_label: Option<Retained<NSTextField>>,
    pending_events: Vec<SettingsUiEvent>,
}

pub struct SettingsWindowController {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    state: Rc<RefCell<SettingsUiState>>,
}

impl SettingsWindowController {
    pub fn new(
        mtm: MainThreadMarker,
        initial_settings: Settings,
        wake_fn: extern "C" fn(*mut c_void),
    ) -> Self {
        let win_width = 640.0;
        let win_height = 700.0;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(win_width, win_height)),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str("BreakTimer — Settings"));
        window.setMinSize(NSSize::new(win_width, win_height));
        window.setMaxSize(NSSize::new(win_width, win_height));
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.center();

        let state = Rc::new(RefCell::new(SettingsUiState {
            mtm,
            wake_fn,
            window: window.clone(),
            saved: initial_settings.clone(),
            draft: initial_settings,
            has_invalid_inputs: false,
            chrome_handlers: Vec::new(),
            tab_handlers: Vec::new(),
            text_delegate: None,
            tabs: None,
            inputs: LiveInputs::empty(),
            save_button: None,
            saved_label: None,
            pending_events: Vec::new(),
        }));

        Self::build_chrome(mtm, &window, &state);
        rebuild_all_tabs(&state);

        Self { mtm, window, state }
    }

    fn build_chrome(
        mtm: MainThreadMarker,
        window: &NSWindow,
        state: &Rc<RefCell<SettingsUiState>>,
    ) {
        let win_width = 640.0;
        let win_height = 700.0;

        let root = FlippedView::new(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(win_width, win_height)),
        );

        let header_title = make_bold_label(
            mtm,
            NSRect::new(NSPoint::new(20.0, 14.0), NSSize::new(260.0, 24.0)),
            "BreakTimer Settings",
            16.0,
        );
        root.addSubview(&header_title);

        let saved_label = make_secondary_label(
            mtm,
            NSRect::new(NSPoint::new(win_width - 260.0, 17.0), NSSize::new(145.0, 20.0)),
            "Settings saved",
            12.0,
        );
        saved_label.setAlignment(NSTextAlignment::Right);
        saved_label.setHidden(true);
        root.addSubview(&saved_label);

        let weak_save = Rc::downgrade(state);
        let save_btn = {
            let mut st = state.borrow_mut();
            let btn = make_button(
                mtm,
                NSRect::new(NSPoint::new(win_width - 104.0, 11.0), NSSize::new(84.0, 30.0)),
                "Save",
                &mut st.chrome_handlers,
                move || {
                    if let Some(rc) = weak_save.upgrade() {
                        handle_save_clicked(&rc);
                    }
                },
            );
            btn.setEnabled(false);
            btn
        };
        root.addSubview(&save_btn);

        let weak_text = Rc::downgrade(state);
        let text_delegate = TextChangeDelegate::new(mtm, move || {
            if let Some(rc) = weak_text.upgrade() {
                sync_text_inputs_to_draft(&rc);
                update_dirty_state(&rc);
            }
        });

        let tab_view = NSTabView::initWithFrame(
            NSTabView::alloc(mtm),
            NSRect::new(
                NSPoint::new(14.0, 50.0),
                NSSize::new(win_width - 28.0, win_height - 62.0),
            ),
        );

        let tab_w = win_width - 56.0;
        let tab_h = win_height - 110.0;

        let (breaks_scroll, breaks_doc) = make_scroll_tab(mtm, tab_w, tab_h);
        let (hours_scroll, hours_doc) = make_scroll_tab(mtm, tab_w, tab_h);
        let (custom_scroll, custom_doc) = make_scroll_tab(mtm, tab_w, tab_h);
        let (system_scroll, system_doc) = make_scroll_tab(mtm, tab_w, tab_h);

        for (title, view) in [
            ("Break Settings", &breaks_scroll),
            ("Working Hours", &hours_scroll),
            ("Customization", &custom_scroll),
            ("System", &system_scroll),
        ] {
            let item = NSTabViewItem::new();
            item.setLabel(&NSString::from_str(title));
            item.setView(Some(view));
            tab_view.addTabViewItem(&item);
        }

        root.addSubview(&tab_view);
        window.setContentView(Some(&root));

        let mut st = state.borrow_mut();
        st.text_delegate = Some(text_delegate);
        st.tabs = Some(TabContainers {
            breaks_scroll,
            breaks_doc,
            hours_scroll,
            hours_doc,
            custom_scroll,
            custom_doc,
            system_scroll,
            system_doc,
        });
        st.save_button = Some(save_btn);
        st.saved_label = Some(saved_label);
    }

    pub fn show(&self, current_settings: &Settings) {
        {
            let mut st = self.state.borrow_mut();
            st.saved = current_settings.clone();
            st.draft = current_settings.clone();
            st.has_invalid_inputs = false;
            if let Some(lbl) = &st.saved_label {
                lbl.setHidden(true);
            }
        }
        rebuild_all_tabs(&self.state);
        update_dirty_state(&self.state);

        let app = NSApplication::sharedApplication(self.mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        self.window.center();
        self.window.makeKeyAndOrderFront(None);
    }

    pub fn sync_saved_settings(&self, current_settings: &Settings) {
        {
            let mut st = self.state.borrow_mut();
            if st.saved == st.draft {
                st.saved = current_settings.clone();
                st.draft = current_settings.clone();
            } else {
                st.saved = current_settings.clone();
            }
        }
        if self.window.isVisible() {
            rebuild_all_tabs(&self.state);
            update_dirty_state(&self.state);
        }
    }

    pub fn show_welcome_dialog(&self) {
        let alert = NSAlert::new(self.mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str("BreakTimer runs in the background"));
        alert.setInformativeText(&NSString::from_str(
            "The app can be accessed via your menu bar.",
        ));
        alert.addButtonWithTitle(&NSString::from_str("Understood, let's go!"));
        alert.runModal();
        let wake_fn = {
            let mut st = self.state.borrow_mut();
            st.pending_events.push(SettingsUiEvent::WelcomeDismissed);
            st.wake_fn
        };
        dispatch_to_main(wake_fn);
    }

    pub fn take_events(&self) -> Vec<SettingsUiEvent> {
        let mut st = self.state.borrow_mut();
        std::mem::take(&mut st.pending_events)
    }
}

fn make_scroll_tab(
    mtm: MainThreadMarker,
    width: f64,
    height: f64,
) -> (Retained<NSScrollView>, Retained<FlippedView>) {
    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setDrawsBackground(false);
    scroll.setBorderType(NSBorderType::NoBorder);

    let doc = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width - 18.0, height)),
    );
    scroll.setDocumentView(Some(&doc));
    (scroll, doc)
}

fn clear_subviews(view: &NSView) {
    let subviews = view.subviews();
    let count = subviews.count();
    for i in (0..count).rev() {
        let sub = subviews.objectAtIndex(i);
        sub.removeFromSuperview();
    }
}

fn sync_text_inputs_to_draft(state: &Rc<RefCell<SettingsUiState>>) {
    let mut st = state.borrow_mut();
    let mut invalid = false;

    if let Some(f) = &st.inputs.title_field {
        st.draft.break_title = f.stringValue().to_string();
    }
    if let Some(tv) = &st.inputs.message_view {
        st.draft.break_message = tv.string().to_string();
    }

    let hms_fields: Vec<(Option<Retained<NSTextField>>, fn(&mut Settings, u32))> = vec![
        (st.inputs.freq_field.clone(), |s, v| {
            s.break_frequency_seconds = v;
        }),
        (st.inputs.length_field.clone(), |s, v| {
            s.break_length_seconds = v;
        }),
        (st.inputs.idle_length_field.clone(), |s, v| {
            s.idle_reset_length_seconds = v;
        }),
        (st.inputs.postpone_length_field.clone(), |s, v| {
            s.postpone_length_seconds = v;
        }),
    ];

    for (field_opt, setter) in hms_fields {
        if let Some(f) = field_opt {
            if !f.isEnabled() {
                f.setTextColor(Some(&NSColor::labelColor()));
                continue;
            }
            match parse_hms(&f.stringValue().to_string()) {
                Some(secs) if secs >= 1 => {
                    f.setTextColor(Some(&NSColor::labelColor()));
                    setter(&mut st.draft, secs);
                }
                _ => {
                    f.setTextColor(Some(&NSColor::systemRedColor()));
                    invalid = true;
                }
            }
        }
    }

    let range_updates: Vec<(
        DayOfWeek,
        usize,
        Retained<NSTextField>,
        Retained<NSTextField>,
    )> = st.inputs.range_fields.clone();

    for (day, idx, from_f, to_f) in range_updates {
        if !from_f.isEnabled() {
            from_f.setTextColor(Some(&NSColor::labelColor()));
            to_f.setTextColor(Some(&NSColor::labelColor()));
            continue;
        }
        let from_opt = parse_hm(&from_f.stringValue().to_string());
        let to_opt = parse_hm(&to_f.stringValue().to_string());

        match from_opt {
            Some(_) => from_f.setTextColor(Some(&NSColor::labelColor())),
            None => {
                from_f.setTextColor(Some(&NSColor::systemRedColor()));
                invalid = true;
            }
        }
        match to_opt {
            Some(_) => to_f.setTextColor(Some(&NSColor::labelColor())),
            None => {
                to_f.setTextColor(Some(&NSColor::systemRedColor()));
                invalid = true;
            }
        }

        if let Some(range) = st.draft.working_hours_mut(day).ranges.get_mut(idx) {
            if let Some(from) = from_opt {
                range.from_minutes = from;
            }
            if let Some(to) = to_opt {
                range.to_minutes = to;
            }
        }
    }

    st.has_invalid_inputs = invalid;
}

fn update_dirty_state(state: &Rc<RefCell<SettingsUiState>>) {
    let st = state.borrow();
    if st.has_invalid_inputs {
        if let Some(btn) = &st.save_button {
            btn.setEnabled(false);
        }
        if let Some(lbl) = &st.saved_label {
            lbl.setStringValue(&NSString::from_str("Invalid time format"));
            lbl.setTextColor(Some(&NSColor::systemRedColor()));
            lbl.setHidden(false);
        }
        return;
    }

    let dirty = st.draft != st.saved;
    if let Some(btn) = &st.save_button {
        btn.setEnabled(dirty);
    }
    if dirty {
        if let Some(lbl) = &st.saved_label {
            lbl.setHidden(true);
        }
    }
}

fn handle_save_clicked(state: &Rc<RefCell<SettingsUiState>>) {
    let window = state.borrow().window.clone();
    // Commit any active NSTextField field editor before reading stringValue().
    window.makeFirstResponder(None);

    sync_text_inputs_to_draft(state);
    if state.borrow().has_invalid_inputs {
        update_dirty_state(state);
        return;
    }

    let wake_fn = {
        let mut st = state.borrow_mut();
        let saved = st.draft.clone();
        st.saved = saved.clone();
        st.pending_events
            .push(SettingsUiEvent::SaveSettings(saved));
        if let Some(btn) = &st.save_button {
            btn.setEnabled(false);
        }
        if let Some(lbl) = &st.saved_label {
            lbl.setStringValue(&NSString::from_str("Settings saved"));
            lbl.setTextColor(Some(&NSColor::secondaryLabelColor()));
            lbl.setHidden(false);
        }
        st.wake_fn
    };
    dispatch_to_main(wake_fn);
    rebuild_all_tabs(state);
}

fn make_switch<F: Fn(bool) + 'static>(
    mtm: MainThreadMarker,
    x: f64,
    y: f64,
    checked: bool,
    disabled: bool,
    handlers: &mut Vec<Retained<ActionHandler>>,
    on_toggle: F,
) -> Retained<NSSwitch> {
    let sw = NSSwitch::initWithFrame(
        NSSwitch::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(38.0, 22.0)),
    );
    sw.setState(if checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    sw.setEnabled(!disabled);
    let sw_clone = sw.clone();
    attach_control_action(mtm, &sw, handlers, move || {
        let is_on = sw_clone.state() == NSControlStateValueOn;
        on_toggle(is_on);
    });
    sw
}

fn make_input_field<F: Fn() + 'static>(
    mtm: MainThreadMarker,
    frame: NSRect,
    value: &str,
    disabled: bool,
    delegate: Option<&Retained<TextChangeDelegate>>,
    handlers: &mut Vec<Retained<ActionHandler>>,
    on_commit: F,
) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
    field.setStringValue(&NSString::from_str(value));
    field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    field.setEnabled(!disabled);
    if let Some(del) = delegate {
        let proto: &ProtocolObject<dyn NSTextFieldDelegate> = ProtocolObject::from_ref(&**del);
        unsafe {
            field.setDelegate(Some(proto));
        }
    }
    attach_control_action(mtm, &field, handlers, on_commit);
    field
}

fn rebuild_all_tabs(state: &Rc<RefCell<SettingsUiState>>) {
    let (
        mtm,
        breaks_scroll,
        breaks_doc,
        hours_scroll,
        hours_doc,
        custom_scroll,
        custom_doc,
        system_scroll,
        system_doc,
        draft,
    ) = {
        let mut st = state.borrow_mut();
        st.tab_handlers.clear();
        st.inputs = LiveInputs::empty();
        let Some(tabs) = &st.tabs else {
            return;
        };
        (
            st.mtm,
            tabs.breaks_scroll.clone(),
            tabs.breaks_doc.clone(),
            tabs.hours_scroll.clone(),
            tabs.hours_doc.clone(),
            tabs.custom_scroll.clone(),
            tabs.custom_doc.clone(),
            tabs.system_scroll.clone(),
            tabs.system_doc.clone(),
            st.draft.clone(),
        )
    };

    let breaks_origin = breaks_scroll.contentView().bounds().origin;
    let hours_origin = hours_scroll.contentView().bounds().origin;
    let custom_origin = custom_scroll.contentView().bounds().origin;
    let system_origin = system_scroll.contentView().bounds().origin;

    clear_subviews(&breaks_doc);
    clear_subviews(&hours_doc);
    clear_subviews(&custom_doc);
    clear_subviews(&system_doc);

    build_breaks_tab(mtm, &breaks_doc, &draft, state);
    build_working_hours_tab(mtm, &hours_doc, &draft, state);
    build_customization_tab(mtm, &custom_doc, &draft, state);
    build_system_tab(mtm, &system_doc, &draft, state);

    breaks_doc.scrollPoint(breaks_origin);
    hours_doc.scrollPoint(hours_origin);
    custom_doc.scrollPoint(custom_origin);
    system_doc.scrollPoint(system_origin);
}

fn mutate_and_refresh<F: FnOnce(&mut Settings)>(state: &Rc<RefCell<SettingsUiState>>, f: F) {
    sync_text_inputs_to_draft(state);
    {
        let mut st = state.borrow_mut();
        f(&mut st.draft);
    }
    rebuild_all_tabs(state);
    update_dirty_state(state);
}

fn update_theme_preview_in_place(state: &Rc<RefCell<SettingsUiState>>, sync_wells: bool) {
    let st = state.borrow();
    let bg = &st.draft.background_color;
    let fg = &st.draft.text_color;
    let bg_col = ns_color_from_hex(bg, 1.0);
    let fg_col = ns_color_from_hex(fg, 1.0);

    if let Some(card) = &st.inputs.theme_card {
        card.setFillColor(&bg_col);
    }
    for lbl in &st.inputs.theme_labels {
        lbl.setTextColor(Some(&fg_col));
    }
    if let Some(lbl) = &st.inputs.prim_hex_label {
        lbl.setStringValue(&NSString::from_str(bg));
    }
    if let Some(lbl) = &st.inputs.text_hex_label {
        lbl.setStringValue(&NSString::from_str(fg));
    }
    if sync_wells {
        if let Some(well) = &st.inputs.prim_well {
            well.setColor(&bg_col);
        }
        if let Some(well) = &st.inputs.text_well {
            well.setColor(&fg_col);
        }
    }
}

fn build_breaks_tab(
    mtm: MainThreadMarker,
    doc: &FlippedView,
    draft: &Settings,
    state: &Rc<RefCell<SettingsUiState>>,
) {
    let card_w = doc.frame().size.width - 24.0;
    let mut y = 12.0;

    // 1. Breaks card
    let breaks_h = 310.0;
    let breaks_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, breaks_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, breaks_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 14.0), NSSize::new(200.0, 22.0)),
        "Breaks",
        14.0,
    ));

    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        let sw = make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            draft.breaks_enabled,
            false,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.breaks_enabled = on);
                }
            },
        );
        inner.addSubview(&sw);
    }

    // Type / Frequency / Length row
    let col_w = (card_w - 56.0) / 3.0;
    inner.addSubview(&make_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 48.0), NSSize::new(col_w, 18.0)),
        "Type",
        12.5,
    ));
    inner.addSubview(&make_label(
        mtm,
        NSRect::new(
            NSPoint::new(16.0 + col_w + 12.0, 48.0),
            NSSize::new(col_w, 18.0),
        ),
        "Frequency (HH:MM:SS)",
        12.5,
    ));
    inner.addSubview(&make_label(
        mtm,
        NSRect::new(
            NSPoint::new(16.0 + (col_w + 12.0) * 2.0, 48.0),
            NSSize::new(col_w, 18.0),
        ),
        "Length (HH:MM:SS)",
        12.5,
    ));

    {
        let mut st = state.borrow_mut();
        let text_del = st.text_delegate.clone();

        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            NSRect::new(NSPoint::new(16.0, 70.0), NSSize::new(col_w, 26.0)),
            false,
        );
        popup.addItemWithTitle(&NSString::from_str("Popup break"));
        popup.addItemWithTitle(&NSString::from_str("Simple notification"));
        popup.selectItemAtIndex(match draft.notification_type {
            NotificationType::Popup => 0,
            NotificationType::Notification => 1,
        });
        popup.setEnabled(draft.breaks_enabled);
        let popup_clone = popup.clone();
        let weak = Rc::downgrade(state);
        attach_control_action(mtm, &popup, &mut st.tab_handlers, move || {
            let idx = popup_clone.indexOfSelectedItem();
            let nt = if idx == 1 {
                NotificationType::Notification
            } else {
                NotificationType::Popup
            };
            if let Some(rc) = weak.upgrade() {
                mutate_and_refresh(&rc, |s| s.notification_type = nt);
            }
        });
        inner.addSubview(&popup);

        let weak_freq = Rc::downgrade(state);
        let freq_field = make_input_field(
            mtm,
            NSRect::new(
                NSPoint::new(16.0 + col_w + 12.0, 71.0),
                NSSize::new(col_w, 24.0),
            ),
            &format_hms(draft.break_frequency_seconds),
            !draft.breaks_enabled,
            text_del.as_ref(),
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_freq.upgrade() {
                    sync_text_inputs_to_draft(&rc);
                    update_dirty_state(&rc);
                }
            },
        );
        inner.addSubview(&freq_field);
        st.inputs.freq_field = Some(freq_field);

        let weak_len = Rc::downgrade(state);
        let len_field = make_input_field(
            mtm,
            NSRect::new(
                NSPoint::new(16.0 + (col_w + 12.0) * 2.0, 71.0),
                NSSize::new(col_w, 24.0),
            ),
            &format_hms(draft.break_length_seconds),
            !draft.breaks_enabled || draft.notification_type != NotificationType::Popup,
            text_del.as_ref(),
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_len.upgrade() {
                    sync_text_inputs_to_draft(&rc);
                    update_dirty_state(&rc);
                }
            },
        );
        inner.addSubview(&len_field);
        st.inputs.length_field = Some(len_field);

        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 110.0), NSSize::new(200.0, 18.0)),
            "Title",
            12.5,
        ));
        let weak_title = Rc::downgrade(state);
        let title_field = make_input_field(
            mtm,
            NSRect::new(NSPoint::new(16.0, 132.0), NSSize::new(card_w - 32.0, 24.0)),
            &draft.break_title,
            !draft.breaks_enabled,
            text_del.as_ref(),
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_title.upgrade() {
                    sync_text_inputs_to_draft(&rc);
                    update_dirty_state(&rc);
                }
            },
        );
        inner.addSubview(&title_field);
        st.inputs.title_field = Some(title_field);

        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 168.0), NSSize::new(200.0, 18.0)),
            "Message",
            12.5,
        ));
        let msg_rect = NSRect::new(NSPoint::new(16.0, 190.0), NSSize::new(card_w - 32.0, 96.0));
        let msg_scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), msg_rect);
        msg_scroll.setHasVerticalScroller(true);
        msg_scroll.setBorderType(NSBorderType::BezelBorder);

        let tv = NSTextView::initWithFrame(
            NSTextView::alloc(mtm),
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(card_w - 48.0, 92.0),
            ),
        );
        tv.setString(&NSString::from_str(&draft.break_message));
        tv.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        tv.setEditable(draft.breaks_enabled);
        if let Some(del) = text_del.as_ref() {
            let proto: &ProtocolObject<dyn NSTextViewDelegate> = ProtocolObject::from_ref(&**del);
            tv.setDelegate(Some(proto));
        }
        msg_scroll.setDocumentView(Some(&tv));
        inner.addSubview(&msg_scroll);
        st.inputs.message_view = Some(tv);
    }

    breaks_card.setContentView(Some(&inner));
    doc.addSubview(&breaks_card);
    y += breaks_h + 14.0;

    // 2. Smart Breaks card
    let smart_h = 154.0;
    let smart_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, smart_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, smart_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Smart Breaks",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Automatically detect natural breaks and reset the break timer.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let text_del = st.text_delegate.clone();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            draft.idle_reset_enabled,
            false,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.idle_reset_enabled = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 64.0), NSSize::new(200.0, 18.0)),
            "Minimum idle time (HH:MM:SS)",
            12.5,
        ));
        let weak_idle = Rc::downgrade(state);
        let idle_field = make_input_field(
            mtm,
            NSRect::new(NSPoint::new(16.0, 86.0), NSSize::new(150.0, 24.0)),
            &format_hms(draft.idle_reset_length_seconds),
            !draft.idle_reset_enabled,
            text_del.as_ref(),
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_idle.upgrade() {
                    sync_text_inputs_to_draft(&rc);
                    update_dirty_state(&rc);
                }
            },
        );
        inner.addSubview(&idle_field);
        st.inputs.idle_length_field = Some(idle_field);

        let weak_notif = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            16.0,
            120.0,
            draft.idle_reset_notification,
            !draft.idle_reset_enabled,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak_notif.upgrade() {
                    mutate_and_refresh(&rc, |s| s.idle_reset_notification = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(62.0, 122.0), NSSize::new(380.0, 18.0)),
            "Show notification when break automatically detected",
            12.5,
        ));
    }
    smart_card.setContentView(Some(&inner));
    doc.addSubview(&smart_card);
    y += smart_h + 14.0;

    // 3. Snooze card
    let snooze_h = 124.0;
    let snooze_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, snooze_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, snooze_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Snooze",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Snoozing allows you to postpone breaks when busy.",
        11.5,
    ));
    let snooze_active = draft.postpone_break_enabled && !draft.immediately_start_breaks;
    {
        let mut st = state.borrow_mut();
        let text_del = st.text_delegate.clone();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            snooze_active,
            draft.immediately_start_breaks,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.postpone_break_enabled = on);
                }
            },
        ));

        let half_w = (card_w - 44.0) / 2.0;
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 62.0), NSSize::new(half_w, 18.0)),
            "Length (HH:MM:SS)",
            12.5,
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(
                NSPoint::new(16.0 + half_w + 12.0, 62.0),
                NSSize::new(half_w, 18.0),
            ),
            "Limit",
            12.5,
        ));

        let weak_len = Rc::downgrade(state);
        let postpone_field = make_input_field(
            mtm,
            NSRect::new(NSPoint::new(16.0, 84.0), NSSize::new(half_w, 24.0)),
            &format_hms(draft.postpone_length_seconds),
            !snooze_active,
            text_del.as_ref(),
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_len.upgrade() {
                    sync_text_inputs_to_draft(&rc);
                    update_dirty_state(&rc);
                }
            },
        );
        inner.addSubview(&postpone_field);
        st.inputs.postpone_length_field = Some(postpone_field);

        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            NSRect::new(
                NSPoint::new(16.0 + half_w + 12.0, 83.0),
                NSSize::new(half_w, 26.0),
            ),
            false,
        );
        for lbl in ["1", "2", "3", "4", "5", "No limit"] {
            popup.addItemWithTitle(&NSString::from_str(lbl));
        }
        let sel_idx = match draft.postpone_limit {
            1..=5 => (draft.postpone_limit - 1) as isize,
            _ => 5,
        };
        popup.selectItemAtIndex(sel_idx);
        popup.setEnabled(snooze_active);
        let popup_clone = popup.clone();
        let weak_lim = Rc::downgrade(state);
        attach_control_action(mtm, &popup, &mut st.tab_handlers, move || {
            let idx = popup_clone.indexOfSelectedItem();
            let val = if (0..=4).contains(&idx) {
                (idx + 1) as u32
            } else {
                0
            };
            if let Some(rc) = weak_lim.upgrade() {
                mutate_and_refresh(&rc, |s| s.postpone_limit = val);
            }
        });
        inner.addSubview(&popup);
    }
    snooze_card.setContentView(Some(&inner));
    doc.addSubview(&snooze_card);
    y += snooze_h + 14.0;

    // 4. Skip card
    let skip_h = 64.0;
    let skip_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, skip_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, skip_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Skip",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Allow skipping breaks entirely without rescheduling them.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            18.0,
            draft.skip_break_enabled && !draft.immediately_start_breaks,
            draft.immediately_start_breaks,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.skip_break_enabled = on);
                }
            },
        ));
    }
    skip_card.setContentView(Some(&inner));
    doc.addSubview(&skip_card);
    y += skip_h + 14.0;

    // 5. Advanced card
    let adv_h = 112.0;
    let adv_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, adv_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, adv_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Advanced",
        14.0,
    ));
    {
        let mut st = state.borrow_mut();
        let weak_imm = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            16.0,
            44.0,
            draft.immediately_start_breaks,
            draft.notification_type != NotificationType::Popup,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak_imm.upgrade() {
                    mutate_and_refresh(&rc, |s| s.immediately_start_breaks = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(62.0, 46.0), NSSize::new(280.0, 18.0)),
            "Immediately start breaks",
            12.5,
        ));

        let weak_end = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            16.0,
            76.0,
            draft.end_break_enabled,
            false,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak_end.upgrade() {
                    mutate_and_refresh(&rc, |s| s.end_break_enabled = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(62.0, 78.0), NSSize::new(280.0, 18.0)),
            "Allow ending break early",
            12.5,
        ));
    }
    adv_card.setContentView(Some(&inner));
    doc.addSubview(&adv_card);
    y += adv_h + 16.0;

    doc.setFrameSize(NSSize::new(doc.frame().size.width, y.max(580.0)));
}

fn build_working_hours_tab(
    mtm: MainThreadMarker,
    doc: &FlippedView,
    draft: &Settings,
    state: &Rc<RefCell<SettingsUiState>>,
) {
    let card_w = doc.frame().size.width - 24.0;
    let mut day_blocks_h = 0.0;
    for day in DayOfWeek::all() {
        let wh = draft.working_hours(*day);
        let rows = if wh.enabled {
            wh.ranges.len().max(1)
        } else {
            1
        };
        day_blocks_h += (rows as f64) * 32.0 + 12.0;
    }

    let card_h = 70.0 + day_blocks_h + 12.0;
    let card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, 12.0), NSSize::new(card_w, card_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, card_h)),
    );

    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Working Hours",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Only show breaks during your configured work schedule.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            draft.working_hours_enabled,
            !draft.breaks_enabled,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.working_hours_enabled = on);
                }
            },
        ));
    }

    let mut y = 68.0;
    for &day in DayOfWeek::all() {
        let wh = draft.working_hours(day);
        let mut st = state.borrow_mut();
        let text_del = st.text_delegate.clone();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            16.0,
            y + 2.0,
            wh.enabled,
            !draft.working_hours_enabled,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.working_hours_mut(day).enabled = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(62.0, y + 4.0), NSSize::new(90.0, 18.0)),
            day.label(),
            13.0,
        ));

        if wh.enabled {
            let range_count = wh.ranges.len();
            for (idx, range) in wh.ranges.iter().enumerate() {
                let row_y = y + (idx as f64) * 32.0;
                let weak_f = Rc::downgrade(state);
                let from_f = make_input_field(
                    mtm,
                    NSRect::new(NSPoint::new(164.0, row_y + 1.0), NSSize::new(64.0, 24.0)),
                    &format_hm(range.from_minutes),
                    !draft.working_hours_enabled,
                    text_del.as_ref(),
                    &mut st.tab_handlers,
                    move || {
                        if let Some(rc) = weak_f.upgrade() {
                            sync_text_inputs_to_draft(&rc);
                            update_dirty_state(&rc);
                        }
                    },
                );
                inner.addSubview(&from_f);

                inner.addSubview(&make_label(
                    mtm,
                    NSRect::new(NSPoint::new(233.0, row_y + 4.0), NSSize::new(14.0, 18.0)),
                    "–",
                    13.0,
                ));

                let weak_t = Rc::downgrade(state);
                let to_f = make_input_field(
                    mtm,
                    NSRect::new(NSPoint::new(248.0, row_y + 1.0), NSSize::new(64.0, 24.0)),
                    &format_hm(range.to_minutes),
                    !draft.working_hours_enabled,
                    text_del.as_ref(),
                    &mut st.tab_handlers,
                    move || {
                        if let Some(rc) = weak_t.upgrade() {
                            sync_text_inputs_to_draft(&rc);
                            update_dirty_state(&rc);
                        }
                    },
                );
                inner.addSubview(&to_f);
                st.inputs.range_fields.push((day, idx, from_f, to_f));

                if idx == 0 {
                    let weak_add = Rc::downgrade(state);
                    let add_btn = make_button(
                        mtm,
                        NSRect::new(NSPoint::new(322.0, row_y), NSSize::new(32.0, 26.0)),
                        "+",
                        &mut st.tab_handlers,
                        move || {
                            if let Some(rc) = weak_add.upgrade() {
                                mutate_and_refresh(&rc, |s| {
                                    s.working_hours_mut(day)
                                        .ranges
                                        .push(WorkingHoursRange::default());
                                });
                            }
                        },
                    );
                    add_btn.setEnabled(draft.working_hours_enabled);
                    inner.addSubview(&add_btn);

                    let weak_all = Rc::downgrade(state);
                    let apply_btn = make_button(
                        mtm,
                        NSRect::new(NSPoint::new(360.0, row_y), NSSize::new(98.0, 26.0)),
                        "Apply to all",
                        &mut st.tab_handlers,
                        move || {
                            if let Some(rc) = weak_all.upgrade() {
                                mutate_and_refresh(&rc, |s| {
                                    let src = s.working_hours(day).clone();
                                    for &d in DayOfWeek::all() {
                                        *s.working_hours_mut(d) = src.clone();
                                    }
                                });
                            }
                        },
                    );
                    apply_btn.setEnabled(draft.working_hours_enabled);
                    inner.addSubview(&apply_btn);
                }

                if range_count > 1 {
                    let rem_x = if idx == 0 { 464.0 } else { 322.0 };
                    let weak_rem = Rc::downgrade(state);
                    let rem_btn = make_button(
                        mtm,
                        NSRect::new(NSPoint::new(rem_x, row_y), NSSize::new(32.0, 26.0)),
                        "−",
                        &mut st.tab_handlers,
                        move || {
                            if let Some(rc) = weak_rem.upgrade() {
                                mutate_and_refresh(&rc, |s| {
                                    let ranges = &mut s.working_hours_mut(day).ranges;
                                    if ranges.len() > 1 && idx < ranges.len() {
                                        ranges.remove(idx);
                                    }
                                });
                            }
                        },
                    );
                    rem_btn.setEnabled(draft.working_hours_enabled);
                    inner.addSubview(&rem_btn);
                }
            }
            y += (range_count as f64) * 32.0 + 10.0;
        } else {
            y += 32.0 + 10.0;
        }
    }

    card.setContentView(Some(&inner));
    doc.addSubview(&card);
    doc.setFrameSize(NSSize::new(doc.frame().size.width, (card_h + 28.0).max(580.0)));
}

fn build_customization_tab(
    mtm: MainThreadMarker,
    doc: &FlippedView,
    draft: &Settings,
    state: &Rc<RefCell<SettingsUiState>>,
) {
    let card_w = doc.frame().size.width - 24.0;
    let mut y = 12.0;

    // 1. Theme card with live colored preview (updated in-place so NSColorPanel stays connected)
    let theme_h = 152.0;
    let theme_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, theme_h)),
    );
    theme_card.setFillColor(&ns_color_from_hex(&draft.background_color, 1.0));

    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, theme_h)),
    );
    let text_col = ns_color_from_hex(&draft.text_color, 1.0);

    let title_lbl = make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 14.0), NSSize::new(200.0, 22.0)),
        "Theme",
        14.0,
    );
    title_lbl.setTextColor(Some(&text_col));
    inner.addSubview(&title_lbl);

    let prim_lbl = make_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 46.0), NSSize::new(160.0, 18.0)),
        "Primary color",
        12.5,
    );
    prim_lbl.setTextColor(Some(&text_col));
    inner.addSubview(&prim_lbl);

    let txt_lbl = make_label(
        mtm,
        NSRect::new(NSPoint::new(220.0, 46.0), NSSize::new(160.0, 18.0)),
        "Text color",
        12.5,
    );
    txt_lbl.setTextColor(Some(&text_col));
    inner.addSubview(&txt_lbl);

    {
        let mut st = state.borrow_mut();

        let prim_well = NSColorWell::initWithFrame(
            NSColorWell::alloc(mtm),
            NSRect::new(NSPoint::new(16.0, 68.0), NSSize::new(72.0, 32.0)),
        );
        prim_well.setColor(&ns_color_from_hex(&draft.background_color, 1.0));
        let prim_clone = prim_well.clone();
        let weak_p = Rc::downgrade(state);
        attach_control_action(mtm, &prim_well, &mut st.tab_handlers, move || {
            let hex = hex_from_ns_color(&prim_clone.color());
            if let Some(rc) = weak_p.upgrade() {
                rc.borrow_mut().draft.background_color = hex;
                update_theme_preview_in_place(&rc, false);
                update_dirty_state(&rc);
            }
        });
        inner.addSubview(&prim_well);

        let prim_hex = make_label(
            mtm,
            NSRect::new(NSPoint::new(96.0, 74.0), NSSize::new(90.0, 18.0)),
            &draft.background_color,
            12.5,
        );
        prim_hex.setTextColor(Some(&text_col));
        inner.addSubview(&prim_hex);

        let text_well = NSColorWell::initWithFrame(
            NSColorWell::alloc(mtm),
            NSRect::new(NSPoint::new(220.0, 68.0), NSSize::new(72.0, 32.0)),
        );
        text_well.setColor(&ns_color_from_hex(&draft.text_color, 1.0));
        let text_clone = text_well.clone();
        let weak_t = Rc::downgrade(state);
        attach_control_action(mtm, &text_well, &mut st.tab_handlers, move || {
            let hex = hex_from_ns_color(&text_clone.color());
            if let Some(rc) = weak_t.upgrade() {
                rc.borrow_mut().draft.text_color = hex;
                update_theme_preview_in_place(&rc, false);
                update_dirty_state(&rc);
            }
        });
        inner.addSubview(&text_well);

        let text_hex = make_label(
            mtm,
            NSRect::new(NSPoint::new(300.0, 74.0), NSSize::new(90.0, 18.0)),
            &draft.text_color,
            12.5,
        );
        text_hex.setTextColor(Some(&text_col));
        inner.addSubview(&text_hex);

        let weak_r = Rc::downgrade(state);
        let reset_btn = make_button(
            mtm,
            NSRect::new(NSPoint::new(16.0, 110.0), NSSize::new(90.0, 28.0)),
            "Reset",
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_r.upgrade() {
                    {
                        let mut st = rc.borrow_mut();
                        let def = Settings::default();
                        st.draft.background_color = def.background_color;
                        st.draft.text_color = def.text_color;
                    }
                    update_theme_preview_in_place(&rc, true);
                    update_dirty_state(&rc);
                }
            },
        );
        reset_btn.setBezelStyle(NSBezelStyle::Push);
        inner.addSubview(&reset_btn);

        st.inputs.theme_card = Some(theme_card.clone());
        st.inputs.theme_labels = vec![
            title_lbl,
            prim_lbl,
            txt_lbl,
            prim_hex.clone(),
            text_hex.clone(),
        ];
        st.inputs.prim_hex_label = Some(prim_hex);
        st.inputs.text_hex_label = Some(text_hex);
        st.inputs.prim_well = Some(prim_well);
        st.inputs.text_well = Some(text_well);
    }

    theme_card.setContentView(Some(&inner));
    doc.addSubview(&theme_card);
    y += theme_h + 14.0;

    // 2. Audio card
    let audio_h = 114.0;
    let audio_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, audio_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, audio_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Audio",
        14.0,
    ));

    let half_w = (card_w - 44.0) / 2.0;
    inner.addSubview(&make_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 42.0), NSSize::new(half_w, 18.0)),
        "Break sound",
        12.5,
    ));
    inner.addSubview(&make_label(
        mtm,
        NSRect::new(
            NSPoint::new(16.0 + half_w + 12.0, 42.0),
            NSSize::new(half_w, 18.0),
        ),
        "Break sound volume",
        12.5,
    ));

    {
        let mut st = state.borrow_mut();
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            NSRect::new(NSPoint::new(16.0, 66.0), NSSize::new(half_w - 86.0, 26.0)),
            false,
        );
        for s in SoundType::all() {
            popup.addItemWithTitle(&NSString::from_str(s.label()));
        }
        let sel_idx = SoundType::all()
            .iter()
            .position(|&s| s == draft.sound_type)
            .unwrap_or(1) as isize;
        popup.selectItemAtIndex(sel_idx);
        let popup_clone = popup.clone();
        let weak_s = Rc::downgrade(state);
        attach_control_action(mtm, &popup, &mut st.tab_handlers, move || {
            let idx = popup_clone.indexOfSelectedItem() as usize;
            let chosen = SoundType::all().get(idx).copied().unwrap_or(SoundType::Gong);
            if let Some(rc) = weak_s.upgrade() {
                sync_text_inputs_to_draft(&rc);
                let (vol, wake_fn) = {
                    let mut st = rc.borrow_mut();
                    st.draft.sound_type = chosen;
                    if let Some(btn) = &st.inputs.preview_button {
                        btn.setEnabled(chosen != SoundType::None);
                    }
                    (st.draft.break_sound_volume as f32, st.wake_fn)
                };
                if chosen != SoundType::None {
                    rc.borrow_mut()
                        .pending_events
                        .push(SettingsUiEvent::PreviewSound {
                            sound: chosen,
                            volume: vol,
                        });
                    dispatch_to_main(wake_fn);
                }
                update_dirty_state(&rc);
            }
        });
        inner.addSubview(&popup);

        let weak_prev = Rc::downgrade(state);
        let preview_btn = make_button(
            mtm,
            NSRect::new(
                NSPoint::new(16.0 + half_w - 78.0, 65.0),
                NSSize::new(78.0, 28.0),
            ),
            "Preview",
            &mut st.tab_handlers,
            move || {
                if let Some(rc) = weak_prev.upgrade() {
                    let wake_fn = {
                        let mut st = rc.borrow_mut();
                        let sound = st.draft.sound_type;
                        let volume = st.draft.break_sound_volume as f32;
                        st.pending_events
                            .push(SettingsUiEvent::PreviewSound { sound, volume });
                        st.wake_fn
                    };
                    dispatch_to_main(wake_fn);
                }
            },
        );
        preview_btn.setEnabled(draft.sound_type != SoundType::None);
        inner.addSubview(&preview_btn);
        st.inputs.preview_button = Some(preview_btn);

        let slider = NSSlider::initWithFrame(
            NSSlider::alloc(mtm),
            NSRect::new(
                NSPoint::new(16.0 + half_w + 12.0, 66.0),
                NSSize::new(half_w - 48.0, 24.0),
            ),
        );
        slider.setMinValue(0.0);
        slider.setMaxValue(1.0);
        slider.setDoubleValue(draft.break_sound_volume);
        slider.setContinuous(true);
        let slider_clone = slider.clone();
        let weak_vol = Rc::downgrade(state);
        attach_control_action(mtm, &slider, &mut st.tab_handlers, move || {
            let v = (slider_clone.doubleValue() * 100.0).round() / 100.0;
            if let Some(rc) = weak_vol.upgrade() {
                {
                    let mut st = rc.borrow_mut();
                    st.draft.break_sound_volume = v;
                    if let Some(lbl) = &st.inputs.volume_label {
                        lbl.setStringValue(&NSString::from_str(&format!(
                            "{}%",
                            (v * 100.0).round() as i32
                        )));
                    }
                }
                update_dirty_state(&rc);
            }
        });
        inner.addSubview(&slider);

        let vol_lbl = make_secondary_label(
            mtm,
            NSRect::new(
                NSPoint::new(card_w - 58.0, 68.0),
                NSSize::new(42.0, 18.0),
            ),
            &format!("{}%", (draft.break_sound_volume * 100.0).round() as i32),
            12.5,
        );
        vol_lbl.setAlignment(NSTextAlignment::Right);
        inner.addSubview(&vol_lbl);
        st.inputs.volume_label = Some(vol_lbl);
    }

    audio_card.setContentView(Some(&inner));
    doc.addSubview(&audio_card);
    y += audio_h + 14.0;

    // 3. Backdrop card
    let backdrop_h = 124.0;
    let backdrop_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, backdrop_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, backdrop_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Backdrop",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Show a colored overlay behind break windows to limit distractions.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            draft.show_backdrop,
            draft.notification_type != NotificationType::Popup,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.show_backdrop = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 64.0), NSSize::new(120.0, 18.0)),
            "Opacity",
            12.5,
        ));
        let slider = NSSlider::initWithFrame(
            NSSlider::alloc(mtm),
            NSRect::new(NSPoint::new(16.0, 86.0), NSSize::new(card_w - 84.0, 24.0)),
        );
        slider.setMinValue(0.2);
        slider.setMaxValue(1.0);
        slider.setDoubleValue(draft.backdrop_opacity);
        slider.setContinuous(true);
        slider.setEnabled(draft.show_backdrop && draft.notification_type == NotificationType::Popup);
        let slider_clone = slider.clone();
        let weak_op = Rc::downgrade(state);
        attach_control_action(mtm, &slider, &mut st.tab_handlers, move || {
            let v = (slider_clone.doubleValue() * 20.0).round() / 20.0;
            if let Some(rc) = weak_op.upgrade() {
                {
                    let mut st = rc.borrow_mut();
                    st.draft.backdrop_opacity = v;
                    if let Some(lbl) = &st.inputs.opacity_label {
                        lbl.setStringValue(&NSString::from_str(&format!(
                            "{}%",
                            (v * 100.0).round() as i32
                        )));
                    }
                }
                update_dirty_state(&rc);
            }
        });
        inner.addSubview(&slider);

        let op_lbl = make_secondary_label(
            mtm,
            NSRect::new(
                NSPoint::new(card_w - 58.0, 88.0),
                NSSize::new(42.0, 18.0),
            ),
            &format!("{}%", (draft.backdrop_opacity * 100.0).round() as i32),
            12.5,
        );
        op_lbl.setAlignment(NSTextAlignment::Right);
        inner.addSubview(&op_lbl);
        st.inputs.opacity_label = Some(op_lbl);
    }

    backdrop_card.setContentView(Some(&inner));
    doc.addSubview(&backdrop_card);
    y += backdrop_h + 16.0;

    doc.setFrameSize(NSSize::new(doc.frame().size.width, y.max(580.0)));
}

fn build_system_tab(
    mtm: MainThreadMarker,
    doc: &FlippedView,
    draft: &Settings,
    state: &Rc<RefCell<SettingsUiState>>,
) {
    let card_w = doc.frame().size.width - 24.0;
    let mut y = 12.0;

    // 1. Start at login card
    let startup_h = 68.0;
    let startup_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, startup_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, startup_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Start at login",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Automatically start BreakTimer when you log into your computer.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            18.0,
            draft.auto_launch,
            false,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.auto_launch = on);
                }
            },
        ));
    }
    startup_card.setContentView(Some(&inner));
    doc.addSubview(&startup_card);
    y += startup_h + 14.0;

    // 2. Menu Bar Text card
    let tray_h = 114.0;
    let tray_card = make_card_box(
        mtm,
        NSRect::new(NSPoint::new(12.0, y), NSSize::new(card_w, tray_h)),
    );
    let inner = FlippedView::new(
        mtm,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(card_w, tray_h)),
    );
    inner.addSubview(&make_bold_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 12.0), NSSize::new(200.0, 20.0)),
        "Menu Bar Text",
        14.0,
    ));
    inner.addSubview(&make_secondary_label(
        mtm,
        NSRect::new(NSPoint::new(16.0, 34.0), NSSize::new(card_w - 84.0, 18.0)),
        "Show timing information next to the menu bar icon.",
        11.5,
    ));
    {
        let mut st = state.borrow_mut();
        let weak = Rc::downgrade(state);
        inner.addSubview(&make_switch(
            mtm,
            card_w - 56.0,
            12.0,
            draft.tray_text_enabled,
            false,
            &mut st.tab_handlers,
            move |on| {
                if let Some(rc) = weak.upgrade() {
                    mutate_and_refresh(&rc, |s| s.tray_text_enabled = on);
                }
            },
        ));
        inner.addSubview(&make_label(
            mtm,
            NSRect::new(NSPoint::new(16.0, 68.0), NSSize::new(80.0, 18.0)),
            "Text",
            12.5,
        ));
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            NSRect::new(NSPoint::new(100.0, 64.0), NSSize::new(240.0, 26.0)),
            false,
        );
        popup.addItemWithTitle(&NSString::from_str("Time to next break"));
        popup.addItemWithTitle(&NSString::from_str("Time since last break"));
        popup.selectItemAtIndex(match draft.tray_text_mode {
            TrayTextMode::TimeToNextBreak => 0,
            TrayTextMode::TimeSinceLastBreak => 1,
        });
        popup.setEnabled(draft.tray_text_enabled);
        let popup_clone = popup.clone();
        let weak_mode = Rc::downgrade(state);
        attach_control_action(mtm, &popup, &mut st.tab_handlers, move || {
            let mode = if popup_clone.indexOfSelectedItem() == 1 {
                TrayTextMode::TimeSinceLastBreak
            } else {
                TrayTextMode::TimeToNextBreak
            };
            if let Some(rc) = weak_mode.upgrade() {
                mutate_and_refresh(&rc, |s| s.tray_text_mode = mode);
            }
        });
        inner.addSubview(&popup);
    }
    tray_card.setContentView(Some(&inner));
    doc.addSubview(&tray_card);
    y += tray_h + 16.0;

    doc.setFrameSize(NSSize::new(doc.frame().size.width, y.max(580.0)));
}
