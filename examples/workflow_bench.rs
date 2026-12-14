//! Release-only synthetic workflow costs; never reads the session clipboard.
use clipcat::{clip_image::ClipImage, clipboard::ClipStore};
use std::{hint::black_box, time::Instant};

fn cpu_ms() -> f64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
        let mut times: [FILETIME; 4] = std::mem::zeroed();
        if GetProcessTimes(GetCurrentProcess(), &mut times[0], &mut times[1], &mut times[2], &mut times[3]) != 0 {
            return times[2..].iter().map(|t| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0).sum();
        }
    }
    0.0
}

fn measure<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let cpu = cpu_ms();
    let start = Instant::now();
    let value = f();
    println!("{name}: wall_ms={:.2} cpu_ms={:.2}", start.elapsed().as_secs_f64() * 1000.0, cpu_ms() - cpu);
    value
}

fn main() {
    if cfg!(debug_assertions) {
        eprintln!("use --release for performance measurements");
        std::process::exit(2);
    }
    let dir = std::env::args().nth(1).expect("pass a synthetic output/profile directory");
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("CLIPCAT_CONFIG_DIR", &dir);
    let mut pm = tiny_skia::Pixmap::new(2048, 1536).unwrap();
    let mut random = 0x12345678u32;
    for pixel in pm.data_mut().chunks_exact_mut(4) {
        for channel in &mut pixel[..3] {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            *channel = (random & 63) as u8 * 4;
        }
        pixel[3] = 255;
    }
    let png = measure("fixture_encode", || pm.encode_png().unwrap());
    std::fs::write(format!("{dir}/large-fixture.png"), &png).unwrap();
    println!("image=2048x1536 png_bytes={}", png.len());
    let image = measure("capture_png_normalize", || ClipImage::from_png(black_box(&png)).unwrap());
    let dib = measure("image_output_dib", || image.to_dib().unwrap());
    measure("capture_dib_normalize", || ClipImage::from_dib(black_box(&dib)).unwrap());
    let mut store = ClipStore::default();
    measure("history_validate_insert", || assert!(store.add_image(image, Some("Synthetic".into()))));
    measure("first_thumbnail", || assert!(store.visible("")[0].thumbnail().is_some()));
    measure("cached_thumbnail_1000", || {
        let row = store.visible("")[0];
        for _ in 0..1000 { black_box(row.thumbnail()); }
    });
    measure("history_atomic_save", || store.save());
    measure("history_load_validate", || black_box(ClipStore::load()));
}
