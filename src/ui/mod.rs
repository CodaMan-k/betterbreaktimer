pub mod break_window;
pub mod settings_window;
pub mod tray;

use crate::settings::parse_hex_color;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message,
};
use objc2_app_kit::{
    NSBezelStyle, NSBox, NSBoxType, NSButton, NSColor, NSColorSpace, NSControl,
    NSControlTextEditingDelegate, NSFont, NSTextDelegate, NSTextField, NSTextFieldDelegate,
    NSTextViewDelegate, NSView,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSRect, NSString};
use std::rc::Rc;

pub struct ActionHandlerIvars {
    callback: Rc<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ActionHandlerIvars]
    pub struct ActionHandler;

    unsafe impl NSObjectProtocol for ActionHandler {}

    impl ActionHandler {
        #[unsafe(method(invoke:))]
        fn invoke(&self, _sender: Option<&AnyObject>) {
            // Keep `self` and callback alive even if the callback clears handler lists.
            let _keep = self.retain();
            let cb = Rc::clone(&self.ivars().callback);
            cb();
        }
    }
);

impl ActionHandler {
    pub fn new<F: Fn() + 'static>(mtm: MainThreadMarker, callback: F) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ActionHandlerIvars {
            callback: Rc::new(callback),
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub struct TextChangeDelegateIvars {
    callback: Rc<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TextChangeDelegateIvars]
    pub struct TextChangeDelegate;

    unsafe impl NSObjectProtocol for TextChangeDelegate {}

    unsafe impl NSControlTextEditingDelegate for TextChangeDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _notification: &NSNotification) {
            let _keep = self.retain();
            let cb = Rc::clone(&self.ivars().callback);
            cb();
        }
    }

    unsafe impl NSTextFieldDelegate for TextChangeDelegate {}

    unsafe impl NSTextDelegate for TextChangeDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            let _keep = self.retain();
            let cb = Rc::clone(&self.ivars().callback);
            cb();
        }
    }

    unsafe impl NSTextViewDelegate for TextChangeDelegate {}
);

impl TextChangeDelegate {
    pub fn new<F: Fn() + 'static>(mtm: MainThreadMarker, callback: F) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TextChangeDelegateIvars {
            callback: Rc::new(callback),
        });
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    pub struct FlippedView;

    unsafe impl NSObjectProtocol for FlippedView {}

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

pub fn ns_color_from_hex(hex: &str, alpha: f64) -> Retained<NSColor> {
    let (r, g, b) = parse_hex_color(hex).unwrap_or((0.086, 0.627, 0.522));
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha)
}

pub fn darker_ns_color_from_hex(hex: &str, alpha: f64) -> Retained<NSColor> {
    let (r, g, b) = parse_hex_color(hex).unwrap_or((0.086, 0.627, 0.522));
    NSColor::colorWithSRGBRed_green_blue_alpha(r * 0.3, g * 0.3, b * 0.3, alpha)
}

pub fn hex_from_ns_color(color: &NSColor) -> String {
    let srgb = NSColorSpace::sRGBColorSpace();
    let converted_opt = color.colorUsingColorSpace(&srgb);
    let converted = converted_opt.as_deref().unwrap_or(color);
    let mut r: f64 = 0.0;
    let mut g: f64 = 0.0;
    let mut b: f64 = 0.0;
    let mut a: f64 = 0.0;
    unsafe {
        converted.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a);
    }
    let ri = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let gi = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let bi = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", ri, gi, bi)
}

pub fn attach_control_action<F: Fn() + 'static>(
    mtm: MainThreadMarker,
    control: &NSControl,
    handlers: &mut Vec<Retained<ActionHandler>>,
    callback: F,
) {
    let handler = ActionHandler::new(mtm, callback);
    unsafe {
        control.setTarget(Some(&handler));
        control.setAction(Some(sel!(invoke:)));
    }
    handlers.push(handler);
}

pub fn make_label(mtm: MainThreadMarker, frame: NSRect, text: &str, size: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFrame(frame);
    label.setFont(Some(&NSFont::systemFontOfSize(size)));
    label
}

pub fn make_bold_label(mtm: MainThreadMarker, frame: NSRect, text: &str, size: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFrame(frame);
    label.setFont(Some(&NSFont::boldSystemFontOfSize(size)));
    label
}

pub fn make_secondary_label(
    mtm: MainThreadMarker,
    frame: NSRect,
    text: &str,
    size: f64,
) -> Retained<NSTextField> {
    let label = make_label(mtm, frame, text, size);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label
}

pub fn make_button<F: Fn() + 'static>(
    mtm: MainThreadMarker,
    frame: NSRect,
    title: &str,
    handlers: &mut Vec<Retained<ActionHandler>>,
    callback: F,
) -> Retained<NSButton> {
    let btn = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    btn.setTitle(&NSString::from_str(title));
    btn.setBezelStyle(NSBezelStyle::Push);
    attach_control_action(mtm, &btn, handlers, callback);
    btn
}

pub fn make_card_box(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSBox> {
    let box_view = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    box_view.setBoxType(NSBoxType::Custom);
    box_view.setCornerRadius(10.0);
    box_view.setBorderWidth(1.0);
    box_view.setBorderColor(&NSColor::separatorColor());
    box_view.setFillColor(&NSColor::controlBackgroundColor());
    box_view.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
    box_view
}
