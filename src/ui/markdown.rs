//! Read Markdown alongside the workspace. GTK owns the widgets for the lifetime of the window.
#[path = "markdown_buffer.rs"]
mod buffer;
#[path = "markdown_file.rs"]
mod file;
pub use file::accepts;
#[path = "markdown_origin.rs"]
mod origin;
#[path = "preview_image.rs"]
mod preview_image;
#[path = "markdown_quote.rs"]
mod quote;
#[path = "markdown_remote.rs"]
mod remote;
#[path = "markdown_remote_reader.rs"]
mod remote_reader;
pub use origin::{for_vte, remote_document, Origin, RemoteDocument};
#[cfg(test)]
pub(crate) use origin::is_current;
pub(crate) use origin::{targets, Target};
pub(crate) use quote::deliver;
pub use remote_reader::open_remote;

pub fn accepts_preview(path: &Path) -> bool {
    file::accepts(path) || preview_image::is_image_path(path)
}
#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;

use crate::{app_state, context_menu, ffi::*, ui_text as text};
use std::{
    cell::RefCell,
    ffi::{c_int, c_void, CStr, CString},
    fs,
    path::{Path, PathBuf},
    ptr,
    time::SystemTime,
};

extern "C" {
    fn gtk_adjustment_get_value(adjustment: *mut GtkAdjustment) -> f64;
    fn gtk_adjustment_set_value(adjustment: *mut GtkAdjustment, value: f64);
    fn vte_terminal_paste_text(vte: *mut GtkWidget, text: *const i8);
    fn gtk_widget_is_ancestor(widget: *mut GtkWidget, ancestor: *mut GtkWidget) -> c_int;
}

struct Reader {
    pane: *mut GtkWidget,
    root: *mut GtkWidget,
    name: *mut GtkWidget,
    search: *mut GtkWidget,
    actions: *mut GtkWidget,
    scroll: *mut GtkWidget,
    image: preview_image::ImageView,
    buffer: buffer::Buffer,
    path: PathBuf,
    entry: *mut GtkWidget,
    refresh: *mut GtkWidget,
    remote: Option<RemoteDocument>,
    picker: quote::Picker,
    request: Option<u64>,
    stamp: Option<(SystemTime, u64)>,
    inline: bool,
    source: String,
    blocks: Vec<(usize, usize)>,
}

thread_local! { static READER: RefCell<Option<Reader>> = const { RefCell::new(None) }; }

// GTK calls the closure once on its main thread, taking ownership of the box.
fn on_gtk_idle<F: FnOnce() + Send + 'static>(callback: F) {
    extern "C" fn invoke<F: FnOnce()>(data: *mut c_void) -> c_int {
        let callback = unsafe { Box::from_raw(data.cast::<F>()) };
        callback();
        0
    }
    let data = Box::into_raw(Box::new(callback));
    unsafe { g_idle_add(invoke::<F>, data.cast()) };
}

fn connect_entry_activate(
    entry: *mut GtkWidget,
    callback: extern "C" fn(*mut GtkWidget, *mut c_void),
) {
    unsafe {
        g_signal_connect_data(
            entry,
            c"activate".as_ptr(),
            callback as *const c_void,
            ptr::null_mut(),
            ptr::null(),
            0,
        );
    }
}

fn button(
    row: *mut GtkWidget,
    label: text::UiText,
    cb: extern "C" fn(*mut GtkWidget, *mut c_void),
) -> *mut GtkWidget {
    unsafe {
        let widget = gtk_button_new_with_label(label.as_ptr());
        crate::connect_click(widget, cb, ptr::null_mut());
        gtk_box_pack_start(row, widget, 0, 0, 0);
        widget
    }
}

fn build_paned_shell(parent: *mut GtkWidget, terminal: *mut GtkWidget) -> (*mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let pane = gtk_paned_new(GTK_ORIENTATION_HORIZONTAL);
        let root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        gtk_paned_pack1(pane, terminal, 1, 1);
        gtk_paned_pack2(pane, root, 0, 1);
        gtk_box_pack_start(parent, pane, 1, 1, 0);
        (pane, root)
    }
}

fn build_header_bar(root: *mut GtkWidget) -> (*mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        let name = gtk_label_new(ptr::null());
        gtk_label_set_ellipsize(name, 3);
        gtk_box_pack_start(bar, name, 1, 1, 0);
        let refresh = button(bar, text::MD_REFRESH, remote_reader::refresh);
        gtk_widget_set_no_show_all(refresh, 1);
        button(bar, text::MD_CLOSE, close);
        gtk_box_pack_start(root, bar, 0, 1, 0);
        (name, refresh)
    }
}

fn build_search_entry(root: *mut GtkWidget) -> *mut GtkWidget {
    unsafe {
        let search = gtk_search_entry_new();
        gtk_entry_set_placeholder_text(search, text::MD_SEARCH.as_ptr());
        gtk_box_pack_start(root, search, 0, 1, 0);
        crate::connect_entry_changed(search, search_changed);
        connect_entry_activate(search, search_next);
        search
    }
}

fn build_action_bar(root: *mut GtkWidget) -> *mut GtkWidget {
    unsafe {
        let actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        button(actions, text::MD_CODE, copy_code);
        button(actions, text::MD_PASTE, paste);
        gtk_box_pack_start(root, actions, 0, 1, 0);
        actions
    }
}

fn build_reader_scroll(root: *mut GtkWidget) -> (*mut GtkWidget, buffer::Buffer) {
    unsafe {
        let scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
        enable_overlay_scrolling(scroll);
        let buffer = buffer::Buffer::new();
        gtk_container_add(scroll, buffer.view);
        gtk_box_pack_start(root, scroll, 1, 1, 0);
        (scroll, buffer)
    }
}

fn finalize_reader_root(root: *mut GtkWidget) {
    unsafe {
        gtk_widget_show_all(root);
        gtk_widget_set_no_show_all(root, 1);
        gtk_widget_set_visible(root, 0);
        g_signal_connect_data(
            root,
            c"destroy".as_ptr(),
            destroyed as *const c_void,
            ptr::null_mut(),
            ptr::null(),
            0,
        );
    }
}

pub fn mount(parent: *mut GtkWidget, terminal: *mut GtkWidget) {
    let (pane, root) = build_paned_shell(parent, terminal);
    let (name, refresh) = build_header_bar(root);
    let entry = remote_reader::mount_path(root);
    let search = build_search_entry(root);
    let actions = build_action_bar(root);
    let picker = quote::Picker::mount(root);
    let (scroll, buffer) = build_reader_scroll(root);
    let image = preview_image::ImageView::mount(root);
    finalize_reader_root(root);
    READER.replace(Some(Reader {
        pane, root, name, search, actions, scroll, image, buffer, entry, refresh, picker,
        path: PathBuf::new(), remote: None, request: None, stamp: None, inline: false,
        source: String::new(), blocks: Vec::new(),
    }));
}

extern "C" fn destroyed(_: *mut GtkWidget, _: *mut c_void) {
    READER.replace(None);
}

extern "C" fn close(_: *mut GtkWidget, _: *mut c_void) {
    READER.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.request = None;
            unsafe { gtk_widget_set_visible(r.root, 0) };
        }
    });
    app_state::focus_active_vte();
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Reader {
    fn update_header(&self) {
        let full_path = self.path.to_string_lossy();
        let short_name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let title = self
            .remote
            .as_ref()
            .map(|doc| format!("{} · {full_path}", doc.host));
        set_label_text(self.name, title.as_deref().unwrap_or(&short_name));
        set_tooltip(self.name, title.as_deref().unwrap_or(&full_path));
    }

    fn reveal_root(&self) {
        unsafe {
            if gtk_widget_get_visible(self.root) == 0 {
                let half = gtk_widget_get_allocated_width(self.pane) / 2;
                gtk_paned_set_position(self.pane, half);
                gtk_widget_set_visible(self.root, 1);
            }
            gtk_widget_grab_focus(self.buffer.view);
        }
    }

    fn show_text_chrome(&self, is_text: bool) {
        let flag = i32::from(is_text);
        unsafe {
            gtk_widget_set_visible(self.search, flag);
            gtk_widget_set_visible(self.actions, flag);
            gtk_widget_set_visible(self.scroll, flag);
        }
        if is_text {
            self.image.hide_and_clear();
        }
    }

    fn show(&self) {
        self.update_header();
        let remote = self.remote.is_some();
        let needs_abs = remote && !self.path.is_absolute();
        unsafe {
            gtk_widget_set_visible(self.refresh, i32::from(remote));
            gtk_widget_set_visible(self.entry, i32::from(needs_abs));
        }
        self.reveal_root();
    }

    fn show_image_payload(&self, bytes: &[u8]) {
        let half = unsafe { gtk_widget_get_allocated_width(self.pane) } / 2;
        let max_w = if half > 120 { half - 24 } else { 520 };
        match self.image.show_bytes(bytes, max_w) {
            Ok(meta) => {
                self.show_text_chrome(false);
                self.show();
                app_state::set_footer_message(&format!("{} · {meta}", self.path.display()));
            }
            Err(err) => app_state::set_footer_message(&format!("{} · {err}", self.path.display())),
        }
    }

    fn update(&mut self, source: String, preserve: bool) {
        self.show_text_chrome(true);
        let (start, end) = self.buffer.bounds();
        let adj = unsafe { gtk_scrolled_window_get_vadjustment(self.scroll) };
        let y = unsafe { gtk_adjustment_get_value(adj) };
        self.blocks = file::code_blocks(&source);
        self.buffer.render(&source, &self.blocks);
        self.source = source;
        if preserve {
            self.buffer.select(start, end, false);
        }
        unsafe { gtk_adjustment_set_value(adj, if preserve { y } else { 0.0 }) };
    }

    fn find_match_byte(&self, query: &str, next: bool) -> Option<usize> {
        let from = if next {
            file::byte_at(&self.source, self.buffer.bounds().1)
        } else {
            0
        };
        self.source[from..]
            .find(query)
            .map(|n| n + from)
            .or_else(|| self.source.find(query))
    }

    fn find(&self, next: bool) {
        let query = unsafe { CStr::from_ptr(gtk_entry_get_text(self.search)) }.to_string_lossy();
        if query.is_empty() {
            return;
        }
        if let Some(byte) = self.find_match_byte(query.as_ref(), next) {
            let start = self.source[..byte].chars().count() as i32;
            let len = query.chars().count() as i32;
            self.buffer.select(start, start + len, true);
        }
    }

    fn reload_local(&mut self) {
        if self.inline {
            return;
        }
        let observed = stamp(&self.path);
        if self.stamp == observed {
            return;
        }
        self.stamp = observed;
        if preview_image::is_image_path(&self.path) {
            match preview_image::read_local_bytes(&self.path) {
                Ok(bytes) => self.show_image_payload(&bytes),
                Err(err) => app_state::set_footer_message(&format!("{} · {err}", self.path.display())),
            }
            return;
        }
        match file::read(&self.path) {
            Ok(source) => self.update(source, true),
            Err(err) => app_state::set_footer_message(&format!("{} · {err}", self.path.display())),
        }
    }

    fn apply_local(
        &mut self,
        path: &Path,
        origin: Option<Origin>,
        observed: Option<(SystemTime, u64)>,
        source: String,
    ) {
        let preserve = !self.inline && self.remote.is_none() && self.path == path;
        self.remote = None;
        self.request = None;
        self.inline = false;
        self.picker.reset(origin.as_ref());
        self.path = path.to_path_buf();
        self.stamp = observed;
        self.update(source, preserve);
        self.show();
    }

    fn apply_local_image(
        &mut self,
        path: &Path,
        observed: Option<(SystemTime, u64)>,
        bytes: &[u8],
    ) {
        self.remote = None;
        self.request = None;
        self.inline = false;
        self.picker.reset(None);
        self.source.clear();
        self.blocks.clear();
        self.path = path.to_path_buf();
        self.stamp = observed;
        self.show_image_payload(bytes);
    }

    fn apply_inline(&mut self, title: &str, source: String, origin: Option<Origin>) {
        self.remote = None;
        self.request = None;
        self.inline = true;
        self.picker.reset(origin.as_ref());
        self.path = PathBuf::from(title);
        self.stamp = None;
        self.update(source, false);
        self.show();
    }
}

pub fn open(path: &Path) {
    open_local(path, for_vte(crate::shortcuts::active_search_vte()));
}

pub fn open_local(path: &Path, origin: Option<Origin>) {
    let observed = stamp(path);
    if preview_image::is_image_path(path) {
        let bytes = match preview_image::read_local_bytes(path) {
            Ok(bytes) => bytes,
            Err(err) => return app_state::set_footer_message(&format!("{} · {err}", path.display())),
        };
        READER.with_borrow_mut(|r| {
            if let Some(r) = r {
                r.apply_local_image(path, observed, &bytes);
            }
        });
        return;
    }
    let source = match file::read(path) {
        Ok(text) => text,
        Err(err) => return app_state::set_footer_message(&format!("{} · {err}", path.display())),
    };
    READER.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.apply_local(path, origin, observed, source);
        }
    });
}

pub fn open_inline_text(title: &str, source: String, origin: Option<Origin>) {
    READER.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.apply_inline(title, source, origin);
        }
    });
}

#[cfg(test)]
pub(super) fn preview_visibility_for_test() -> (bool, bool) {
    READER.with_borrow(|slot| {
        let Some(r) = slot else { return (false, false) };
        unsafe {
            (
                gtk_widget_get_visible(r.image.scroll) != 0,
                gtk_widget_get_visible(r.scroll) != 0,
            )
        }
    })
}

pub fn reload() {
    READER.with_borrow_mut(|slot| {
        let Some(r) = slot else { return };
        if unsafe { gtk_widget_get_visible(r.root) } == 0 {
            return;
        }
        r.picker.sync();
        if r.remote.is_none() {
            r.reload_local();
        }
    });
}

extern "C" fn search_changed(_: *mut GtkWidget, _: *mut c_void) {
    READER.with_borrow(|r| {
        if let Some(r) = r {
            r.find(false);
        }
    });
}

extern "C" fn search_next(_: *mut GtkWidget, _: *mut c_void) {
    READER.with_borrow(|r| {
        if let Some(r) = r {
            r.find(true);
        }
    });
}

extern "C" fn copy_code(_: *mut GtkWidget, _: *mut c_void) {
    READER.with_borrow(|r| {
        let Some(r) = r else { return };
        let cursor = file::byte_at(&r.source, r.buffer.bounds().0);
        if let Some(&(a, b)) = r.blocks.iter().find(|&&(a, b)| a <= cursor && cursor <= b) {
            context_menu::copy_text_to_clipboard(&r.source[a..b]);
        } else {
            app_state::set_footer_message(text::MD_BLOCK_HINT.as_str());
        }
    });
}

fn selected_paste_cstring() -> Option<CString> {
    READER.with_borrow(|slot| {
        let r = slot.as_ref()?;
        let (a, b) = r.buffer.bounds();
        if a == b {
            return None;
        }
        let slice = &r.source[file::byte_at(&r.source, a)..file::byte_at(&r.source, b)];
        CString::new(slice).ok()
    })
}

extern "C" fn paste(_: *mut GtkWidget, _: *mut c_void) {
    let Some(text) = selected_paste_cstring() else {
        return;
    };
    let vte = crate::shortcuts::active_search_vte();
    if app_state::has_live_vte(vte) {
        unsafe {
            gtk_widget_grab_focus(vte);
            vte_terminal_paste_text(vte, text.as_ptr());
        }
    }
}

pub fn open_last() {
    let path = app_state::with_app(|app| {
        let s = app.sessions.iter().find(|s| s.id == app.active_id)?;
        let cwd = s.active_local_cwd()?;
        file::last_path(&crate::handoff::extract_vte_text(s.active_vte()), &cwd)
    })
    .flatten();
    if let Some(path) = path {
        open(&path);
    } else {
        app_state::set_footer_message(text::MD_EMPTY.as_str());
    }
}

fn focused_reader_search(win: *mut GtkWidget) -> Option<*mut GtkWidget> {
    let focus = unsafe { gtk_window_get_focus(win) };
    READER.with_borrow(|r| {
        let r = r.as_ref()?;
        let inside = !focus.is_null() && unsafe { gtk_widget_is_ancestor(focus, r.root) != 0 };
        inside.then_some(r.search)
    })
}

fn is_global_passthrough_shortcut(key: u32, modifiers: u32) -> bool {
    if modifiers & GDK_MOD1_MASK != 0 || modifiers == GDK_CONTROL_MASK | GDK_SHIFT_MASK {
        return true;
    }
    modifiers == GDK_CONTROL_MASK && matches!(char::from_u32(key), Some('k' | ','))
}

pub fn route_key(win: *mut GtkWidget, key: u32, mods: u32) -> Option<c_int> {
    let search = focused_reader_search(win)?;
    if key == 0xff1b {
        close(ptr::null_mut(), ptr::null_mut());
        return Some(1);
    }
    let modifiers = mods & (GDK_CONTROL_MASK | GDK_SHIFT_MASK | GDK_MOD1_MASK);
    if modifiers == GDK_CONTROL_MASK && key == u32::from(b'f') {
        unsafe { gtk_widget_grab_focus(search) };
        return Some(1);
    }
    (!is_global_passthrough_shortcut(key, modifiers)).then_some(0)
}
