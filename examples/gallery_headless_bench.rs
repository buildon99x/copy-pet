//! Release-only, windowless gallery cost breakdown. No clipboard or app loop.
//!
//! Build first, then run only when no compiler/performance run is active:
//! target/release/examples/gallery_headless_bench --run --cpu 1 --samples 30
//!   --renders 100 --out target/gallery-headless.json
//!
//! The Windows process pins itself to one CPU and BelowNormal priority. Use
//! --cpu 0 only for a coordinated app-equivalent run; keep observers off CPU 0.
//! The results do not include Win32 surface allocation/presentation or scheduling
//! latency while another process waits for a window message.

use clipcat::{
    accessibility::{Command, Model, Surface},
    cat::CatKind,
    cat_picker::{CatPicker, HEIGHT, WIDTH},
    clipboard::ClipStore,
    hunter_art::{CatArt, FRAME_COUNT},
    i18n::Lang,
    pet::Pet,
    state::Persist,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{hint::black_box, path::PathBuf, time::Instant};
use tiny_skia::{Pixmap, Transform};

#[derive(Serialize)]
struct Sample {
    wall_ms: f64,
    cpu_ms: Option<f64>,
}

#[cfg(windows)]
fn cpu_ms() -> Option<f64> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut times = [FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    }; 4];
    // SAFETY: Four writable FILETIME values and this process's pseudo-handle.
    let [created, exited, kernel, user] = &mut times;
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
    let ticks =
        |time: &FILETIME| u64::from(time.dwLowDateTime) | (u64::from(time.dwHighDateTime) << 32);
    (ok != 0).then(|| (ticks(&times[2]) + ticks(&times[3])) as f64 / 10_000.0)
}
#[cfg(not(windows))]
fn cpu_ms() -> Option<f64> {
    None
}

#[cfg(windows)]
fn pin(cpu: usize) -> Value {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetPriorityClass, GetProcessAffinityMask, SetPriorityClass,
        SetProcessAffinityMask, BELOW_NORMAL_PRIORITY_CLASS,
    };
    assert!(cpu < usize::BITS as usize, "select one valid logical CPU");
    let mut process_mask = 0usize;
    let mut system_mask = 0usize;
    // SAFETY: Current-process pseudo-handle and writable masks. The benchmark
    // changes only its own scheduling parameters, never another process.
    unsafe {
        let process = GetCurrentProcess();
        assert_ne!(
            GetProcessAffinityMask(process, &mut process_mask, &mut system_mask),
            0
        );
        let mask = 1usize << cpu;
        assert_ne!(
            system_mask & mask,
            0,
            "requested CPU is outside system affinity"
        );
        assert_ne!(SetProcessAffinityMask(process, mask), 0);
        assert_ne!(SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS), 0);
        assert_ne!(
            GetProcessAffinityMask(process, &mut process_mask, &mut system_mask),
            0
        );
        let priority = GetPriorityClass(process);
        assert_eq!(process_mask, mask);
        assert_eq!(priority, BELOW_NORMAL_PRIORITY_CLASS);
        json!({"affinity_mask":format!("0x{process_mask:x}"),"priority_class":priority,"below_normal":true})
    }
}
#[cfg(not(windows))]
fn pin(_cpu: usize) -> Value {
    panic!("this diagnostic's affinity/CPU-time instrumentation targets Windows");
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Sample) {
    let cpu = cpu_ms();
    let start = Instant::now();
    let value = black_box(f());
    let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    let cpu_ms = cpu_ms().zip(cpu).map(|(end, start)| end - start);
    (value, Sample { wall_ms, cpu_ms })
}
fn repeat<T>(count: usize, mut f: impl FnMut() -> T) -> Vec<Sample> {
    (0..count)
        .map(|_| {
            let (value, sample) = timed(&mut f);
            black_box(&value);
            drop(value); // Production gallery closing is measured separately.
            sample
        })
        .collect()
}
fn phase(name: &str, samples: Vec<Sample>) -> Value {
    let mut values: Vec<_> = samples.iter().map(|sample| sample.wall_ms).collect();
    values.sort_by(f64::total_cmp);
    let percentile = |fraction: f64| values[((values.len() - 1) as f64 * fraction).ceil() as usize];
    json!({"phase":name,"n":samples.len(),"first_wall_ms":samples[0].wall_ms,
        "min_ms":values[0],"p50_ms":percentile(0.5),"p95_ms":percentile(0.95),
        "p99_ms":percentile(0.99),"max_ms":values.last(),
        "cpu_total_ms":samples.iter().map(|sample|sample.cpu_ms).collect::<Option<Vec<_>>>().map(|times|times.iter().sum::<f64>()),
        "samples":samples})
}
fn arg(args: &[String], key: &str, default: &str) -> String {
    args.iter()
        .position(|value| value == key)
        .map(|index| {
            args.get(index + 1)
                .unwrap_or_else(|| panic!("missing value for {key}"))
                .clone()
        })
        .unwrap_or_else(|| default.to_owned())
}
fn require_release() {
    #[cfg(debug_assertions)]
    panic!("performance measurements require --release");
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    if !args.iter().any(|arg| arg == "--run") {
        println!("Build with --release, then run this executable with --run --cpu 1 --samples 30 --renders 100 --out FILE. Do not measure alongside a compiler or active app test.");
        return;
    }
    require_release();
    let count: usize = arg(&args, "--samples", "30").parse().unwrap();
    let renders: usize = arg(&args, "--renders", "100").parse().unwrap();
    assert!((1..=1000).contains(&count) && (1..=10000).contains(&renders));
    let cpu: usize = arg(&args, "--cpu", "1").parse().unwrap();
    let scheduling = pin(cpu);
    let lang = Lang::from_code(&arg(&args, "--lang", "en")).expect("--lang en or ko");
    let selected = CatKind::from_id(&arg(&args, "--cat", "ragdoll"));
    let config = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("gallery-bench-config-{}", std::process::id()));
    std::fs::create_dir_all(&config).unwrap();
    // This single-threaded diagnostic never reads or writes the user's history.
    std::env::set_var("CLIPCAT_CONFIG_DIR", &config);
    let mut state = Persist::default();
    state.set_lang(lang);
    state.cat_kind = selected.id().into();
    state.auto_update = false;
    state.sound_mode = 0;
    let mut pet = Pet::new(state);
    pet.clips = ClipStore::default();
    let mut phases = Vec::new();
    let mut opens = Vec::new();
    let mut allocations = Vec::new();
    let mut paints = Vec::new();
    let mut trees = Vec::new();
    let mut conversions = Vec::new();
    let mut closes = Vec::new();
    let mut model = Model::new();
    for _ in 0..count {
        let (_, sample) = timed(|| pet.open_cat_picker());
        opens.push(sample);
        assert_eq!(pet.cat_picker.as_ref().unwrap().selected, selected);
        let (w, h) = pet.canvas_size();
        let (mut canvas, sample) = timed(|| Pixmap::new(w as u32, h as u32).unwrap());
        allocations.push(sample);
        let (_, sample) = timed(|| pet.render(&mut canvas));
        paints.push(sample);
        let (tree, sample) = timed(|| model.update(&pet, Surface::Companion));
        trees.push(sample);
        black_box(tree);
        let mut bgra = vec![0; canvas.data().len()];
        let (_, sample) = timed(|| {
            for (dest, src) in bgra.chunks_exact_mut(4).zip(canvas.data().chunks_exact(4)) {
                dest.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
            }
            black_box(&bgra);
        });
        conversions.push(sample);
        let (_, sample) = timed(|| pet.apply_accessibility_command(Command::Close));
        closes.push(sample);
    }
    for (name, samples) in [
        ("pet_open_gallery", opens),
        ("pet_canvas_allocate", allocations),
        ("pet_render_gallery", paints),
        ("accessibility_gallery_full_tree", trees),
        ("bgra_copy_without_os_present", conversions),
        ("pet_close_gallery", closes),
    ] {
        phases.push(phase(name, samples));
    }
    // Match the soak's cancel path: highlight the next cat, preview its copy
    // mode, then Escape without applying. Reopening must replace only the
    // compact preview whose kind differs from the persisted selected cat.
    pet.open_cat_picker();
    pet.panel_nav(clipcat::panel::NavKey::Right);
    pet.panel_char('2');
    pet.panel_nav(clipcat::panel::NavKey::Esc);
    let mut cancelled_reopens = Vec::new();
    let mut next_previews = Vec::new();
    for _ in 0..count {
        let (_, sample) = timed(|| pet.open_cat_picker());
        cancelled_reopens.push(sample);
        assert_eq!(pet.cat_picker.as_ref().unwrap().selected, selected);
        assert_eq!(pet.cat_picker.as_ref().unwrap().mode(), 0);
        let (_, sample) = timed(|| pet.panel_nav(clipcat::panel::NavKey::Right));
        next_previews.push(sample);
        pet.panel_char('2');
        pet.panel_nav(clipcat::panel::NavKey::Esc);
    }
    phases.push(phase(
        "pet_reopen_after_cancelled_next_preview",
        cancelled_reopens,
    ));
    phases.push(phase("pet_change_preview_next_kind", next_previews));
    phases.push(phase(
        "cat_picker_construct",
        repeat(count, || CatPicker::new(selected)),
    ));
    phases.push(phase(
        "thumbnail_decode_12",
        repeat(count, || {
            CatKind::ALL
                .into_iter()
                .map(|kind| black_box(CatArt::load_thumbnail(kind).unwrap()).cache_bytes())
                .sum::<usize>()
        }),
    ));
    phases.push(phase(
        "thumbnail_decode_and_scale_12",
        repeat(count, || {
            CatKind::ALL
                .into_iter()
                .map(|kind| {
                    let art = CatArt::load_thumbnail(kind).unwrap();
                    let mut pm = Pixmap::new(96, 72).unwrap();
                    art.draw(
                        &mut pm,
                        0,
                        Transform::from_translate(0.0, -56.0).post_scale(0.4, 0.4),
                    );
                    pm
                })
                .collect::<Vec<_>>()
        }),
    ));
    phases.push(phase(
        "preview_decode",
        repeat(count, || CatArt::load_preview(selected).unwrap()),
    ));
    phases.push(phase(
        "preview_decode_and_scale",
        repeat(count, || {
            let art = CatArt::load_preview(selected).unwrap();
            (0..FRAME_COUNT)
                .map(|frame| {
                    let mut pm = Pixmap::new(120, 90).unwrap();
                    art.draw(
                        &mut pm,
                        frame,
                        Transform::from_translate(0.0, -56.0).post_scale(0.5, 0.5),
                    );
                    pm
                })
                .collect::<Vec<_>>()
        }),
    ));
    let picker = CatPicker::new(selected);
    let mut canvas = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
    phases.push(phase(
        "gallery_paint_only_warm",
        repeat(renders, || picker.draw(&mut canvas, (0.0, 0.0), lang)),
    ));
    let result = json!({"diagnostic":"headless gallery release cost breakdown","cpu":cpu,"priority":"BelowNormal","measured_scheduling":scheduling,
        "selected_cat":selected.id(),"language":lang.code(),"density":1,
        "no_gui":true,"no_clipboard":true,"no_os_present":true,
        "compact_thumbnail_pixel_bytes":12*96*72*4,"compact_preview_pixel_bytes":FRAME_COUNT*120*90*4,
        "phases":phases});
    if let Some(index) = args.iter().position(|arg| arg == "--out") {
        let path = PathBuf::from(args.get(index + 1).expect("missing --out FILE"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    }
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
}
