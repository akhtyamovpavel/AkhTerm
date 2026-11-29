use super::*;
use crate::ffi::{gdk_pixbuf_new, gdk_pixbuf_save_to_bufferv, g_free};
use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};

pub(crate) fn encode_sample_png_bytes(w: i32, h: i32) -> Vec<u8> {
    unsafe {
        let pix = gdk_pixbuf_new(0, 1, 8, w, h);
        let (mut buf, mut size) = (ptr::null_mut(), 0usize);
        let ok = gdk_pixbuf_save_to_bufferv(
            pix, &mut buf, &mut size, c"png".as_ptr(),
            ptr::null_mut(), ptr::null_mut(), ptr::null_mut(),
        );
        assert_ne!(ok, 0);
        let out = std::slice::from_raw_parts(buf as *const u8, size).to_vec();
        g_free(buf.cast());
        g_object_unref(pix);
        out
    }
}

#[test]
fn accepts_supported_image_extensions_case_insensitively() {
    for ext in ["png", "PNG", "jpg", "jpeg", "WEBP", "svg"] {
        assert!(is_image_path(Path::new(&format!("shot.{ext}"))));
    }
    for bad in ["notes.md", "main.rs", "blob.bin", "README"] {
        assert!(!is_image_path(Path::new(bad)));
    }
}

#[test]
fn scales_dimensions_preserving_aspect_ratio_without_upscaling() {
    assert_eq!(scale_dimensions(320, 200, 600, 1200), (320, 200));
    assert_eq!(scale_dimensions(1600, 800, 800, 1200), (800, 400));
    assert_eq!(scale_dimensions(400, 2400, 800, 1200), (200, 1200));
    assert_eq!(format_image_meta(800, 600, 500), "800×600 · 1 KB");
}

#[test]
fn headless_image_preview_switches_cleanly_between_png_markdown_and_inline_text() {
    with_headless_gtk(|| {
        let win = unsafe { crate::ffi::gtk_window_new(crate::ffi::GTK_WINDOW_TOPLEVEL) };
        let parent = unsafe { gtk_box_new(crate::ffi::GTK_ORIENTATION_HORIZONTAL, 0) };
        let terminal = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        unsafe { gtk_container_add(win, parent) };
        crate::markdown::mount(parent, terminal);

        let dir = std::env::temp_dir().join(format!("akhterm_img_prev_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("chart.png");
        let md = dir.join("notes.md");
        std::fs::write(&png, encode_sample_png_bytes(48, 32)).unwrap();
        std::fs::write(&md, "# Title\n\nBody\n").unwrap();

        crate::markdown::open_local(&png, None);
        pump_gtk_events();
        let (img_vis_1, md_vis_1) = crate::markdown::preview_visibility_for_test();
        assert!(img_vis_1 && !md_vis_1);

        crate::markdown::open_local(&md, None);
        pump_gtk_events();
        let (img_vis_2, md_vis_2) = crate::markdown::preview_visibility_for_test();
        assert!(!img_vis_2 && md_vis_2);

        crate::markdown::open_inline_text("stdin preview", "## Inline\n".into(), None);
        pump_gtk_events();
        let (img_vis_3, md_vis_3) = crate::markdown::preview_visibility_for_test();
        assert!(!img_vis_3 && md_vis_3);

        unsafe { crate::ffi::gtk_widget_destroy(win) };
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn preview_image_meets_maintainability_index_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("preview_image.rs"));
    assert!(mi >= 62.0, "preview_image.rs MI {mi:.2} < 62.0");
}
