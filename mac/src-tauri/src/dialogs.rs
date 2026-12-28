//! The boxes a page asks with: `confirm()`, `alert()` and `prompt()`.
//!
//! The web view shows them only if its UI delegate does, and wry's delegate
//! has no such methods. WebKit then answers for the user as if Cancel was
//! pressed, so a page that asks before it deletes something deletes nothing
//! and shows nothing. The methods are added to the delegate's class, which
//! every web view of the app shares, popups included.

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{ffi, sel, MainThreadMarker};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSTextField};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::WKWebView;

/// Gives `view`, and every web view made after it, the three boxes.
pub fn install(view: &WKWebView) {
    // SAFETY: called on the main thread, as `&WKWebView` is only had there. Each function takes the
    // arguments WKUIDelegate declares for its selector, which the type string spells out.
    unsafe {
        let Some(delegate) = view.UIDelegate() else {
            return;
        };
        let object: &AnyObject = (*delegate).as_ref();
        let class = object.class() as *const AnyClass as *mut AnyClass;
        ffi::class_addMethod(
            class,
            sel!(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:),
            std::mem::transmute::<AlertPanel, Imp>(alert),
            c"v@:@@@@?".as_ptr(),
        );
        ffi::class_addMethod(
            class,
            sel!(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:),
            std::mem::transmute::<ConfirmPanel, Imp>(confirm),
            c"v@:@@@@?".as_ptr(),
        );
        ffi::class_addMethod(
            class,
            sel!(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:),
            std::mem::transmute::<PromptPanel, Imp>(prompt),
            c"v@:@@@@@?".as_ptr(),
        );
        // WebKit looks up which methods a delegate has when it is set, so it is set again.
        view.setUIDelegate(None);
        view.setUIDelegate(Some(&delegate));
    }
}

type AlertPanel =
    extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSString, &AnyObject, &DynBlock<dyn Fn()>);
type ConfirmPanel = extern "C-unwind" fn(
    &AnyObject,
    Sel,
    &AnyObject,
    &NSString,
    &AnyObject,
    &DynBlock<dyn Fn(Bool)>,
);
type PromptPanel = extern "C-unwind" fn(
    &AnyObject,
    Sel,
    &AnyObject,
    &NSString,
    Option<&NSString>,
    &AnyObject,
    &DynBlock<dyn Fn(*mut NSString)>,
);

// WebKit raises an exception for a box whose `done` is never called, or called twice.

extern "C-unwind" fn alert(
    _this: &AnyObject,
    _cmd: Sel,
    _view: &AnyObject,
    message: &NSString,
    _frame: &AnyObject,
    done: &DynBlock<dyn Fn()>,
) {
    if let Some(mtm) = MainThreadMarker::new() {
        let panel = NSAlert::new(mtm);
        panel.setMessageText(message);
        panel.addButtonWithTitle(&NSString::from_str("확인"));
        panel.runModal();
    }
    done.call(());
}

extern "C-unwind" fn confirm(
    _this: &AnyObject,
    _cmd: Sel,
    _view: &AnyObject,
    message: &NSString,
    _frame: &AnyObject,
    done: &DynBlock<dyn Fn(Bool)>,
) {
    let yes = MainThreadMarker::new().is_some_and(|mtm| accepted(&question(message, mtm)));
    done.call((Bool::new(yes),));
}

extern "C-unwind" fn prompt(
    _this: &AnyObject,
    _cmd: Sel,
    _view: &AnyObject,
    message: &NSString,
    default: Option<&NSString>,
    _frame: &AnyObject,
    done: &DynBlock<dyn Fn(*mut NSString)>,
) {
    let typed = MainThreadMarker::new().and_then(|mtm| {
        let panel = question(message, mtm);
        let field = NSTextField::textFieldWithString(default.unwrap_or(&NSString::new()), mtm);
        field.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(300.0, 24.0),
        ));
        panel.setAccessoryView(Some(&field));
        panel.window().setInitialFirstResponder(Some(&field));
        accepted(&panel).then(|| field.stringValue())
    });
    done.call((typed.as_ref().map_or(std::ptr::null_mut(), |text| {
        Retained::as_ptr(text).cast_mut()
    }),));
}

fn question(message: &NSString, mtm: MainThreadMarker) -> Retained<NSAlert> {
    let panel = NSAlert::new(mtm);
    panel.setMessageText(message);
    panel.addButtonWithTitle(&NSString::from_str("확인"));
    // AppKit gives Escape only to a button titled "Cancel".
    panel
        .addButtonWithTitle(&NSString::from_str("취소"))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));
    panel
}

fn accepted(panel: &NSAlert) -> bool {
    panel.runModal() == NSAlertFirstButtonReturn
}
