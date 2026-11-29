//! GTK3 modal dialogs and callbacks for Files drawer New Folder, Rename, and Delete.

use std::ffi::{c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr;

use crate::app::app_state::{set_footer_message, with_app};
use crate::ffi::*;
use crate::files::crud::{create_local_dir, create_remote_dir, delete_local_entry, delete_remote_entry, rename_local_entry, rename_remote_entry};
use crate::files::drawer::{current_endpoint, refresh_current};
use crate::files::drawer_rows::clone_row_payload;
use crate::files::FileEndpoint;
use crate::ui_text::i18n_text::{FILES_CANCEL_BTN, FILES_CONFIRM_BTN, FILES_DELETE_TITLE, FILES_NEW_FOLDER_TITLE, FILES_RENAME_TITLE};

extern "C" {
    fn gtk_dialog_new() -> *mut GtkWidget;
    fn gtk_dialog_get_content_area(dialog: *mut GtkWidget) -> *mut GtkWidget;
    fn gtk_dialog_set_default_response(dialog: *mut GtkWidget, response_id: c_int);
    fn gtk_window_set_transient_for(window: *mut GtkWidget, parent: *mut GtkWidget);
}

fn prepare_modal_dialog(title: &str, body: *mut GtkWidget) -> *mut GtkWidget {
    let c_title = CString::new(title).unwrap_or_default();
    unsafe {
        let dlg = gtk_dialog_new();
        gtk_window_set_title(dlg, c_title.as_ptr());
        let parent = with_app(|a| a.win).unwrap_or(ptr::null_mut());
        if !parent.is_null() { gtk_window_set_transient_for(dlg, parent); }
        gtk_dialog_add_button(dlg, FILES_CANCEL_BTN.cstr().as_ptr(), GTK_RESPONSE_CANCEL);
        gtk_dialog_add_button(dlg, FILES_CONFIRM_BTN.cstr().as_ptr(), GTK_RESPONSE_ACCEPT);
        gtk_dialog_set_default_response(dlg, GTK_RESPONSE_ACCEPT);
        gtk_box_pack_start(gtk_dialog_get_content_area(dlg) as *mut GtkBox, body, 0, 0, 8);
        gtk_widget_show_all(dlg);
        dlg
    }
}

fn prompt_entry_name(title: &str, initial: &str) -> Option<String> {
    let c_init = CString::new(initial).unwrap_or_default();
    unsafe {
        let entry = gtk_entry_new();
        gtk_entry_set_text(entry, c_init.as_ptr());
        let dlg = prepare_modal_dialog(title, entry);
        let resp = gtk_dialog_run(dlg);
        let raw = CStr::from_ptr(gtk_entry_get_text(entry)).to_string_lossy().into_owned();
        gtk_widget_destroy(dlg);
        (resp == GTK_RESPONSE_ACCEPT && !raw.trim().is_empty()).then_some(raw)
    }
}

fn confirm_action(title: &str, detail: &str) -> bool {
    let c_detail = CString::new(detail).unwrap_or_default();
    unsafe {
        let lbl = gtk_label_new(c_detail.as_ptr());
        let dlg = prepare_modal_dialog(title, lbl);
        let resp = gtk_dialog_run(dlg);
        gtk_widget_destroy(dlg);
        resp == GTK_RESPONSE_ACCEPT
    }
}

fn finish_crud(res: std::io::Result<()>) {
    if let Err(err) = res { set_footer_message(&err.to_string()); } else { refresh_current(); }
}

extern "C" fn on_new_folder_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    let Some(ep) = current_endpoint() else { return };
    let Some(name) = prompt_entry_name(FILES_NEW_FOLDER_TITLE.as_str(), "") else { return };
    finish_crud(match ep {
        FileEndpoint::Local { cwd } => create_local_dir(&cwd, &name).map(|_| ()),
        FileEndpoint::Remote { route, cwd, .. } => create_remote_dir(&route, &cwd, &name),
    });
}

extern "C" fn on_rename_clicked(_btn: *mut GtkWidget, data: *mut c_void) {
    let Some((entry, ep)) = clone_row_payload(data) else { return };
    let Some(new_name) = prompt_entry_name(FILES_RENAME_TITLE.as_str(), &entry.name) else { return };
    if new_name == entry.name { return; }
    finish_crud(match ep {
        FileEndpoint::Local { .. } => rename_local_entry(Path::new(&entry.full_path), &new_name).map(|_| ()),
        FileEndpoint::Remote { route, .. } => rename_remote_entry(&route, &entry.full_path, &new_name),
    });
}

extern "C" fn on_delete_clicked(_btn: *mut GtkWidget, data: *mut c_void) {
    let Some((entry, ep)) = clone_row_payload(data) else { return };
    if !confirm_action(FILES_DELETE_TITLE.as_str(), &entry.full_path) { return; }
    finish_crud(match ep {
        FileEndpoint::Local { .. } => delete_local_entry(Path::new(&entry.full_path)),
        FileEndpoint::Remote { route, .. } => delete_remote_entry(&route, &entry.full_path),
    });
}

pub(crate) fn new_folder_cb() -> extern "C" fn(*mut GtkWidget, *mut c_void) { on_new_folder_clicked }
pub(crate) fn rename_cb() -> extern "C" fn(*mut GtkWidget, *mut c_void) { on_rename_clicked }
pub(crate) fn delete_cb() -> extern "C" fn(*mut GtkWidget, *mut c_void) { on_delete_clicked }
