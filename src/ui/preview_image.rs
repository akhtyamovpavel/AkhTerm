//! Side-panel GdkPixbuf image loader, aspect-preserving scaler, and GTK view.

use crate::ffi::*;
use std::{fs::File, io::{self, Read}, os::unix::fs::OpenOptionsExt, path::Path, ptr};

pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

pub fn is_image_path(path: &Path) -> bool {
    const EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg"];
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else { return false };
    EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

pub fn read_local_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::options().read(true).custom_flags(0o4000).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES {
        return Err(io::Error::other("Image preview requires a regular file up to 16 MiB"));
    }
    read_bounded_bytes(file)
}

pub fn read_bounded_bytes(input: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(io::Error::other("Image preview payload empty or exceeds 16 MiB"));
    }
    Ok(bytes)
}

pub fn scale_dimensions(w: i32, h: i32, max_w: i32, max_h: i32) -> (i32, i32) {
    if w <= 0 || h <= 0 || max_w <= 0 || max_h <= 0 {
        return (w.max(1), h.max(1));
    }
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let ratio = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
    (((w as f64 * ratio).round() as i32).max(1), ((h as f64 * ratio).round() as i32).max(1))
}

fn check_loader_call(ok: i32, err: *mut std::ffi::c_void, msg: &str) -> Result<(), String> {
    if ok != 0 {
        return Ok(());
    }
    if !err.is_null() {
        unsafe { g_error_free(err) };
    }
    Err(msg.to_owned())
}

fn finish_loader(loader: *mut std::ffi::c_void) -> Result<*mut GdkPixbuf, String> {
    let mut err = ptr::null_mut();
    check_loader_call(unsafe { gdk_pixbuf_loader_close(loader, &mut err) }, err, "failed to finalize image")?;
    let raw = unsafe { gdk_pixbuf_loader_get_pixbuf(loader) };
    if raw.is_null() {
        return Err("decoded image buffer was null".to_owned());
    }
    unsafe { g_object_ref(raw) };
    Ok(raw)
}

fn decode_pixbuf_from_bytes(bytes: &[u8]) -> Result<*mut GdkPixbuf, String> {
    if bytes.is_empty() {
        return Err("empty image data".to_owned());
    }
    let loader = unsafe { gdk_pixbuf_loader_new() };
    if loader.is_null() {
        return Err("failed to allocate GdkPixbufLoader".to_owned());
    }
    let mut err = ptr::null_mut();
    let ok = unsafe { gdk_pixbuf_loader_write(loader, bytes.as_ptr(), bytes.len(), &mut err) };
    let res = check_loader_call(ok, err, "failed to decode image bytes").and_then(|()| finish_loader(loader));
    unsafe { g_object_unref(loader) };
    res
}

fn fit_pixbuf(src: *mut GdkPixbuf, max_w: i32) -> (*mut GdkPixbuf, i32, i32) {
    let (ow, oh) = unsafe { (gdk_pixbuf_get_width(src), gdk_pixbuf_get_height(src)) };
    let (tw, th) = scale_dimensions(ow, oh, max_w.max(360), 1200);
    if tw == ow && th == oh {
        return (src, ow, oh);
    }
    let scaled = unsafe { gdk_pixbuf_scale_simple(src, tw, th, 2) };
    if scaled.is_null() {
        return (src, ow, oh);
    }
    unsafe { g_object_unref(src) };
    (scaled, ow, oh)
}

fn pack_image_widgets(root: *mut GtkWidget) -> (*mut GtkWidget, *mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let (scroll, inner) = (gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut()), gtk_box_new(GTK_ORIENTATION_VERTICAL, 6));
        crate::ffi::enable_overlay_scrolling(scroll);
        let (image, meta) = (gtk_image_new(), gtk_label_new(ptr::null()));
        gtk_scrolled_window_set_policy(scroll, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
        gtk_box_pack_start(inner, image, 1, 1, 4);
        gtk_box_pack_start(inner, meta, 0, 0, 4);
        gtk_container_add(scroll, inner);
        gtk_box_pack_start(root, scroll, 1, 1, 0);
        (scroll, image, meta)
    }
}

pub struct ImageView {
    pub scroll: *mut GtkWidget,
    image: *mut GtkWidget,
    meta: *mut GtkWidget,
}

impl ImageView {
    pub fn mount(root: *mut GtkWidget) -> Self {
        let (scroll, image, meta) = pack_image_widgets(root);
        unsafe {
            gtk_widget_set_no_show_all(scroll, 1);
            gtk_widget_set_visible(scroll, 0);
        }
        Self { scroll, image, meta }
    }

    pub fn show_bytes(&self, bytes: &[u8], max_w: i32) -> Result<String, String> {
        let raw = decode_pixbuf_from_bytes(bytes)?;
        let (pixbuf, orig_w, orig_h) = fit_pixbuf(raw, max_w);
        let summary = format_image_meta(orig_w, orig_h, bytes.len());
        unsafe {
            gtk_image_set_from_pixbuf(self.image, pixbuf);
            g_object_unref(pixbuf);
            set_label_text(self.meta, &summary);
            gtk_widget_set_visible(self.scroll, 1);
        }
        Ok(summary)
    }

    pub fn hide_and_clear(&self) {
        unsafe {
            gtk_image_clear(self.image);
            set_label_text(self.meta, "");
            gtk_widget_set_visible(self.scroll, 0);
        }
    }
}

pub fn format_image_meta(w: i32, h: i32, bytes: usize) -> String {
    format!("{w}×{h} · {} KB", (bytes / 1024).max(1))
}

#[cfg(test)]
#[path = "preview_image_tests.rs"]
mod tests;
