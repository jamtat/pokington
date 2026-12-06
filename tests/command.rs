#![cfg(unix)]

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use pokington::{
    catalogue::{ArtworkRef, Catalogue},
    command::{self, CommandError, Runtime},
    serebii,
    store::Store,
    terminal::Terminal,
};
use rand::{SeedableRng, rngs::StdRng};

type Failure = Box<dyn std::error::Error>;
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self, Failure> {
        loop {
            let path = std::env::temp_dir().join(format!(
                "pokington-command-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error.into()),
            }
        }
    }
    fn store(&self) -> Result<Store, Failure> {
        Ok(Store::at(self.0.join("data"))?)
    }
    fn install(&self) -> Result<Store, Failure> {
        let store = self.store()?;
        let installed = store.root().join("installed");
        fs::create_dir_all(&installed)?;
        fs::write(
            installed.join("catalogue.json"),
            serde_json::to_vec(&catalogue()?)?,
        )?;
        Ok(store)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn catalogue() -> Result<Catalogue, Failure> {
    let index = serebii::parse_index(include_str!("fixtures/serebii-index.html"))?;
    let link = index.species.first().ok_or("missing fixture species")?;
    let hub = serebii::parse_hub(include_str!("fixtures/serebii-charizard.html"), link)?;
    let mut catalogue = Catalogue::from_serebii(
        &index,
        vec![serebii::reconcile(&hub, &[])?],
        "00000000000000000000000000000001",
    )?;
    let template = catalogue
        .species
        .first()
        .ok_or("missing catalogue species")?
        .clone();
    catalogue.species = ["Mew", "Mewtwo", "Eevee", "Flabébé"]
        .into_iter()
        .zip(1_u32..)
        .map(|(name, id)| {
            let mut species = template.clone();
            species.id = id;
            species.name = name.into();
            species
        })
        .collect();
    // Unequal form counts must not change the probability of selecting a species.
    for (species, forms) in catalogue.species.iter_mut().zip(1..) {
        species.forms.sort_by_key(|form| form.key != "original");
        species.forms.truncate(forms);
    }
    catalogue.source.min_id = 1;
    catalogue.source.max_id = 4;
    for (form, ordinal) in catalogue
        .species
        .iter_mut()
        .flat_map(|species| &mut species.forms)
        .zip(1_u64..)
    {
        form.local_artwork = ArtworkRef::new(format!(
            "artwork/00000000000000000000000000000001-{ordinal}.png"
        ))?;
    }
    catalogue.validate()?;
    Ok(catalogue)
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}
async fn invoke(store: &Store, args: Vec<OsString>) -> Result<(u8, String, String), Failure> {
    let (code, stdout, stderr) = invoke_bytes(store, args, Terminal::default()).await?;
    Ok((code, String::from_utf8(stdout)?, stderr))
}

async fn invoke_bytes(
    store: &Store,
    args: Vec<OsString>,
    terminal: Terminal,
) -> Result<(u8, Vec<u8>, String), Failure> {
    let source = pokington::bootstrap::Bootstrap::with_http(
        pokington::source::http_client_builder()
            .https_only(false)
            .build()?,
        "http://127.0.0.1:0",
    );
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = command::run(
        args,
        || {
            Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(23))
                .with_terminal(terminal)
                .with_bootstrap(source))
        },
        &mut stdout,
        &mut stderr,
    )
    .await;
    Ok((code, stdout, String::from_utf8(stderr)?))
}

#[test]
fn selection_is_repeatable_distinct_and_uses_species_names_only() {
    let catalogue = catalogue().unwrap();
    let mut first = StdRng::seed_from_u64(7);
    let mut second = StdRng::seed_from_u64(7);
    let selected = command::choose(&catalogue, 3, &[], &[], &mut first).unwrap();
    assert_eq!(
        selected,
        command::choose(&catalogue, 3, &[], &[], &mut second).unwrap()
    );
    assert_eq!(selected.len(), 3);
    assert_eq!(selected.iter().collect::<BTreeSet<_>>().len(), 3);
    let all = command::choose(&catalogue, 4, &[], &[], &mut first).unwrap();
    assert_eq!(
        all.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from(["Mew", "Mewtwo", "Eevee", "Flabébé"])
    );
    assert!(matches!(
        command::choose(&catalogue, 5, &[], &[], &mut first),
        Err(CommandError::Insufficient {
            requested: 5,
            available: 4
        })
    ));
    assert_eq!(
        command::choose(&catalogue, 0, &[], &[], &mut first).unwrap(),
        Vec::<&str>::new()
    );
}

#[test]
fn seeded_sampling_reaches_all_ordered_pairs_without_form_weighting() {
    let catalogue = catalogue().unwrap();
    let mut rng = StdRng::seed_from_u64(64);
    let mut pairs = BTreeMap::<Vec<&str>, usize>::new();
    for _ in 0..2400 {
        let pair = command::choose(&catalogue, 2, &[], &[], &mut rng).unwrap();
        let count = pairs.entry(pair).or_default();
        *count = count.saturating_add(1);
    }
    assert_eq!(pairs.len(), 12);
    assert!(pairs.values().all(|count| (140..=260).contains(count)));
}

#[tokio::test]
async fn parser_handles_help_version_and_invalid_arguments_before_runtime_creation() {
    for (words, expected) in [
        (vec!["pokington", "--help"], 0),
        (vec!["pokington", "--version"], 0),
        (vec!["pokington", "choose", "--help"], 0),
        (vec!["pokington", "bootstrap", "--help"], 0),
        (vec!["pokington", "art", "--help"], 0),
        (vec!["pokington"], 2),
        (vec!["pokington", "choose"], 2),
        (vec!["pokington", "choose", "-c", "-1"], 2),
        (vec!["pokington", "choose", "-c", "no"], 2),
        (
            vec!["pokington", "choose", "-c", "9999999999999999999999999"],
            2,
        ),
        (vec!["pokington", "bootstrap", "--unknown"], 2),
        (vec!["pokington", "art", "--width", "0"], 2),
        (vec!["pokington", "art", "--width", "-1"], 2),
        (
            vec!["pokington", "art", "--mode", "png", "--width", "64px"],
            2,
        ),
        (vec!["pokington", "art", "--mode", "invalid"], 2),
        (vec!["pokington", "art", "--color", "invalid"], 2),
        (vec!["pokington", "art", "--no-newline"], 2),
        (vec!["pokington", "art", "--mode", "png", "--name"], 2),
        (vec!["pokington", "art", "--mode", "markdown", "--name"], 2),
        (vec!["pokington", "art", "--title"], 2),
    ] {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = command::run::<_, _, StdRng>(
            args(&words),
            || panic!("parser accessed runtime: {words:?}"),
            &mut stdout,
            &mut stderr,
        )
        .await;
        assert_eq!(code, expected, "{words:?}");
        if expected == 0 {
            assert_ne!(stdout, b"");
            assert_eq!(stderr, b"");
        } else {
            assert_eq!(stdout, b"");
            assert_ne!(stderr, b"");
        }
    }
}

#[tokio::test]
async fn art_protocol_help_and_argument_errors_do_not_create_runtime() {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = command::run::<_, _, StdRng>(
        ["pokington", "art", "--help"],
        || panic!("help accessed runtime"),
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(stderr, b"");
    let help = String::from_utf8(stdout).unwrap();
    assert!(help.contains("--protocol <PROTOCOL>"));
    assert!(help.contains("Requires --mode img"));
    assert!(help.contains("[possible values: kitty, sixel, iterm2]"));
    assert!(help.contains("[possible values: auto, img, blocks, ascii, png, markdown]"));
    assert!(help.contains("Pixels for PNG and Markdown, columns for terminal output"));

    for (mode, protocol, diagnostic) in [
        (None, "kitty", "--protocol requires --mode img"),
        (Some("auto"), "kitty", "--protocol requires --mode img"),
        (Some("blocks"), "kitty", "--protocol requires --mode img"),
        (Some("ascii"), "kitty", "--protocol requires --mode img"),
        (Some("png"), "kitty", "--protocol requires --mode img"),
        (Some("img"), "halfblocks", "invalid value 'halfblocks'"),
    ] {
        let mut words = vec!["pokington", "art", "--protocol", protocol];
        if let Some(mode) = mode {
            words.extend(["--mode", mode]);
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = command::run::<_, _, StdRng>(
            words,
            || panic!("invalid protocol arguments accessed runtime"),
            &mut stdout,
            &mut stderr,
        )
        .await;
        assert_eq!(code, 2, "{mode:?}, {protocol}");
        assert_eq!(stdout, b"");
        let error = String::from_utf8(stderr).unwrap();
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[tokio::test]
async fn runner_applies_repeatable_exact_and_unicode_exclusions_and_clean_output() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    let (code, stdout, stderr) = invoke(
        &store,
        args(&["pokington", "choose", "-c", "3", "-e", "mEw"]),
    )
    .await
    .unwrap();
    assert_eq!(code, 0);
    assert_eq!(
        stdout.lines().collect::<BTreeSet<_>>(),
        BTreeSet::from(["Mewtwo", "Eevee", "Flabébé"])
    );
    assert_eq!(stderr, "");
    let (code, stdout, stderr) = invoke(
        &store,
        args(&[
            "pokington",
            "choose",
            "--count",
            "1",
            "-e",
            "mEw",
            "--exclude",
            "MEWTWO",
            "-e",
            "FLABÉBÉ",
            "-e",
            "unknown",
            "-e",
            "Mew",
        ]),
    )
    .await
    .unwrap();
    assert_eq!(code, 0);
    assert_eq!(stdout, "Eevee\n");
    assert_eq!(stderr, "");
    let (code, stdout, stderr) = invoke(&store, args(&["pokington", "choose", "-c", "4"]))
        .await
        .unwrap();
    assert_eq!(code, 0);
    assert_eq!(
        stdout.lines().collect::<BTreeSet<_>>(),
        BTreeSet::from(["Mew", "Mewtwo", "Eevee", "Flabébé"])
    );
    assert!(stdout.ends_with('\n'));
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn runner_matches_substrings_in_multiple_files_and_reports_exhaustion() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    let first = temp.0.join("first.txt");
    let second = temp.0.join("second.txt");
    fs::write(&first, "before MEWTWO after").unwrap();
    fs::write(&second, "FLABÉBÉ").unwrap();
    let mut words = args(&["pokington", "choose", "-c", "1"]);
    words.extend([first.into_os_string(), second.into_os_string()]);
    let (code, stdout, stderr) = invoke(&store, words.clone()).await.unwrap();
    assert_eq!(code, 0);
    assert_eq!(stdout, "Eevee\n");
    assert_eq!(stderr, "");
    words.extend(args(&["-e", "EEVEE"]));
    let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(stderr.contains("only 0 eligible species"));
    let (code, stdout, stderr) = invoke(&store, args(&["pokington", "choose", "-c", "5"]))
        .await
        .unwrap();
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(stderr.contains("cannot choose 5"));
}

#[tokio::test]
async fn runner_validates_every_file_before_output_even_for_zero() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    let valid = temp.0.join("valid.txt");
    let invalid = temp.0.join("invalid-utf8.txt");
    let missing = temp.0.join("missing.txt");
    fs::write(&valid, "unrelated").unwrap();
    fs::write(&invalid, [0xff, 0xfe]).unwrap();
    for file in [&missing, &invalid, &temp.0] {
        for count in ["0", "1"] {
            let mut words = args(&["pokington", "choose", "-c", count]);
            words.extend([
                valid.clone().into_os_string(),
                file.clone().into_os_string(),
            ]);
            let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
            assert_eq!(code, 1);
            assert_eq!(stdout, "");
            assert!(stderr.contains(&file.display().to_string()));
        }
    }
    let (code, stdout, stderr) = invoke(&store, args(&["pokington", "choose", "-c", "0"]))
        .await
        .unwrap();
    assert_eq!(code, 0);
    assert_eq!(stdout, "");
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn invalid_installed_metadata_produces_offline_repair_error() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    fs::write(store.root().join("installed/catalogue.json"), b"broken").unwrap();
    let (code, stdout, stderr) = invoke(&store, args(&["pokington", "choose", "-c", "1"]))
        .await
        .unwrap();
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(stderr.contains("pokington bootstrap"));
    assert!(!stderr.contains("Downloading"));
}

#[test]
fn executable_returns_clap_status_and_uses_separate_output_streams() {
    for words in [
        vec!["--help"],
        vec!["--version"],
        vec!["choose", "--help"],
        vec!["bootstrap", "--help"],
        vec!["art", "--help"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_pokington"))
            .args(words)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_ne!(output.stdout, b"");
        assert_eq!(output.stderr, b"");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_pokington"))
        .args(["choose", "-c", "-1"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert_ne!(output.stderr, b"");
}

fn install_artwork(store: &Store) -> Result<(), Failure> {
    use image::{DynamicImage, Rgba, RgbaImage};
    let image = RgbaImage::from_pixel(8, 8, Rgba([255, 255, 255, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image).write_to(&mut bytes, image::ImageFormat::Png)?;
    fs::create_dir_all(store.root().join("artwork"))?;
    for form in catalogue()?.forms() {
        fs::write(
            store.root().join(form.local_artwork.as_str()),
            bytes.get_ref(),
        )?;
    }
    Ok(())
}

#[tokio::test]
async fn art_excludes_species_using_repeated_exact_names_without_excluding_forms() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let mut catalogue = catalogue().unwrap();
    for species in &mut catalogue.species {
        for form in &mut species.forms {
            form.display_name = format!("{} {}", species.name, form.key);
        }
    }
    fs::write(
        store.root().join("installed/catalogue.json"),
        serde_json::to_vec(&catalogue).unwrap(),
    )
    .unwrap();
    let eevee = catalogue
        .species
        .iter()
        .find(|s| s.name == "Eevee")
        .unwrap();
    for form in &eevee.forms {
        let words = args(&[
            "pokington",
            "art",
            "--name",
            "--width",
            "4",
            "-e",
            "mEw",
            "--exclude",
            "MEWTWO",
            "-e",
            "FLABÉBÉ",
            "-e",
            "unknown",
            "-e",
            "Mew",
            // Form keys must not act as species exclusions.
            "-e",
            &form.key,
        ]);
        for selection in [vec![], vec!["--form", &form.key]] {
            let mut selected = words.clone();
            selected.extend(args(&selection));
            let (code, stdout, stderr) = invoke(&store, selected).await.unwrap();
            assert_eq!((code, stderr.as_str()), (0, ""));
            assert!(stdout.lines().last().unwrap().starts_with("Eevee "));
            if !selection.is_empty() {
                assert!(stdout.ends_with(&format!("{}\n", form.display_name)));
            }
        }
        // A named or numeric request must also respect exclusions, including alternate forms.
        for name in ["Eevee", "3"] {
            let mut selected = words.clone();
            selected.extend(args(&[name, "--form", &form.key, "-e", "EEVEE"]));
            let (code, stdout, stderr) = invoke(&store, selected).await.unwrap();
            assert_eq!((code, stdout.as_str()), (1, ""));
            assert!(stderr.contains("Pokémon is excluded: Eevee"));
        }
    }
}

#[tokio::test]
async fn art_combines_multiple_exclusion_files_with_exact_names_and_reports_exhaustion() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let first = temp.0.join("first.txt");
    let second = temp.0.join("second.txt");
    fs::write(&first, "before MEWTWO after").unwrap();
    fs::write(&second, "FLABÉBÉ").unwrap();
    let mut words = args(&["pokington", "art", "--name", "--width", "4"]);
    for file in [&first, &second] {
        words.push("--exclude-file".into());
        words.push(file.as_os_str().into());
    }
    // Only Eevee remains; its forms are all available.
    let (code, stdout, stderr) = invoke(&store, words.clone()).await.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""));
    assert_ne!(stdout, "");
    // File substring matching excludes both Mew and Mewtwo, for names and IDs alike.
    for name in ["Mew", "2", "Flabébé"] {
        let mut selected = words.clone();
        selected.push(name.into());
        let (code, stdout, stderr) = invoke(&store, selected).await.unwrap();
        assert_eq!((code, stdout.as_str()), (1, ""));
        assert!(stderr.contains("Pokémon is excluded:"));
    }
    words.extend(args(&["-e", "eEvEe"]));
    let (code, stdout, stderr) = invoke(&store, words.clone()).await.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.contains("no eligible artwork remains"));
    words.extend(args(&["--form", "original"]));
    let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.contains("no artwork matches form"));
}

#[tokio::test]
async fn art_validates_every_exclusion_file_before_bootstrap_or_output() {
    let temp = Temp::new().unwrap();
    // An empty store proves file validation happens before automatic bootstrap.
    let store = temp.store().unwrap();
    let valid = temp.0.join("valid.txt");
    let invalid = temp.0.join("invalid-utf8.txt");
    let missing = temp.0.join("missing.txt");
    fs::write(&valid, "unrelated").unwrap();
    fs::write(&invalid, [0xff, 0xfe]).unwrap();
    for file in [&missing, &invalid, &temp.0] {
        let mut words = args(&["pokington", "art", "--name"]);
        for path in [&valid, file] {
            words.push("--exclude-file".into());
            words.push(path.as_os_str().into());
        }
        let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
        assert_eq!((code, stdout.as_str()), (1, ""));
        assert!(stderr.contains("exclusion file"));
        assert!(stderr.contains(&file.display().to_string()));
        assert!(!stderr.contains("Downloading"));
    }
}

#[tokio::test]
async fn art_runner_uses_local_data_and_redirected_color_policy() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let (code, stdout, stderr) = invoke(
        &store,
        args(&["pokington", "art", "mEw", "--width", "original"]),
    )
    .await
    .unwrap();
    assert_eq!(code, 0);
    assert_eq!(stdout, "@@@@@@@@\n".repeat(8));
    assert_eq!(stderr, "");
    let (code, stdout, stderr) = invoke(
        &store,
        args(&[
            "pokington",
            "art",
            "1",
            "--mode",
            "ascii",
            "--width",
            "4",
            "--color",
            "always",
        ]),
    )
    .await
    .unwrap();
    assert_eq!(code, 0);
    assert!(stdout.contains("\x1b[38;2;255;255;255m@"));
    assert_eq!(stdout.lines().count(), 2);
    assert_eq!(stderr, "");
    let (code, stdout, stderr) = invoke(
        &store,
        args(&[
            "pokington",
            "art",
            "--form",
            "ORIGINAL",
            "--mode",
            "blocks",
            "--width",
            "original",
            "--color",
            "never",
        ]),
    )
    .await
    .unwrap();
    assert_eq!(code, 0);
    assert_eq!(stdout, "████████\n".repeat(4));
    assert_eq!(stderr, "");
}

fn install_export_alternate(store: &Store) -> Result<(String, image::RgbaImage), Failure> {
    use image::{ImageFormat, Rgba, RgbaImage};

    install_artwork(store)?;
    let mut catalogue = catalogue()?;
    let alternate = catalogue
        .species
        .get_mut(1)
        .and_then(|species| species.forms.get_mut(1))
        .ok_or("missing alternate artwork fixture")?;
    alternate.display_name = r"Mewtwo [Mega] \ *X*".into();
    let alternate_path = store.root().join(alternate.local_artwork.as_str());
    let alternate_key = alternate.key.clone();
    catalogue.validate()?;
    fs::write(
        store.root().join("installed/catalogue.json"),
        serde_json::to_vec(&catalogue)?,
    )?;

    let mut crop = RgbaImage::from_pixel(3, 4, Rgba([20, 100, 50, 190]));
    crop.put_pixel(1, 1, Rgba([200, 30, 120, 0]));
    let mut source = RgbaImage::new(8, 6);
    image::imageops::replace(&mut source, &crop, 2, 1);
    source.save_with_format(alternate_path, ImageFormat::Png)?;
    Ok((alternate_key, crop))
}

#[tokio::test]
async fn art_exports_share_cropped_png_pixels_and_ignore_terminal_geometry() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use image::ImageFormat;
    use pokington::{art::Geometry, text_art::Depth};

    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    let (alternate_key, crop) = install_export_alternate(&store).unwrap();
    let terminal = Terminal {
        geometry: Geometry {
            columns: 1,
            rows: 1,
            cell_width: 9,
            cell_height: 18,
        },
        is_terminal: true,
        unicode: true,
        depth: Depth::TrueColor,
    };
    for (width, dimensions) in [
        (None, crop.dimensions()),
        (Some("original"), crop.dimensions()),
        (Some("5"), (5, 7)),
    ] {
        let mut words = vec![
            "pokington",
            "art",
            "Mewtwo",
            "--form",
            &alternate_key,
            "--color",
            "always",
        ];
        if let Some(width) = width {
            words.extend(["--width", width]);
        }
        words.extend(["--mode", "png"]);
        let (code, png, stderr) = invoke_bytes(&store, args(&words), Terminal::default())
            .await
            .unwrap();
        assert_eq!((code, stderr.as_str()), (0, ""));
        assert!(png.ends_with(b"\0\0\0\0IEND\xaeB`\x82"));
        let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(decoded.dimensions(), dimensions);
        if width == Some("5") {
            assert!(decoded.pixels().any(|pixel| (1..255).contains(&pixel[3])));
            let (code, terminal_png, stderr) =
                invoke_bytes(&store, args(&words), terminal).await.unwrap();
            assert_eq!((code, stderr.as_str()), (0, ""));
            assert_eq!(terminal_png, png);
        } else {
            assert_eq!(decoded, crop);
        }
        words.pop();
        words.push("markdown");
        let (code, markdown, stderr) = invoke(&store, args(&words)).await.unwrap();
        assert_eq!((code, stderr.as_str()), (0, ""));
        let payload = markdown
            .strip_prefix(r"![Mewtwo \[Mega\] \\ \*X\*](data:image/png;base64,")
            .unwrap()
            .strip_suffix(")\n")
            .unwrap();
        assert_eq!(STANDARD.decode(payload).unwrap(), png);
    }

    let original_args = args(&["pokington", "art", "Mewtwo", "--mode", "png"]);
    let (code, png, stderr) = invoke_bytes(&store, original_args, Terminal::default())
        .await
        .unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""));
    let original = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
    assert_eq!((original.width(), original.height()), (8, 8));
}

#[tokio::test]
async fn art_export_rejects_a_width_that_overflows_portrait_height() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    let (alternate_key, _) = install_export_alternate(&store).unwrap();
    let words = args(&[
        "pokington",
        "art",
        "Mewtwo",
        "--form",
        &alternate_key,
        "--mode",
        "png",
        "--width",
        "4294967295",
    ]);
    let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(
        stderr.contains("width is too large for this image"),
        "{stderr}"
    );
}

#[tokio::test]
async fn art_exports_report_stdout_flush_errors() {
    use std::io::{self, Write};

    struct FailingFlush(Vec<u8>);
    impl Write for FailingFlush {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("flush failed"))
        }
    }

    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let mut stdout = FailingFlush(Vec::new());
    let mut stderr = Vec::new();
    let code = command::run(
        ["pokington", "art", "Mew", "--mode", "png"],
        || Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(23))),
        &mut stdout,
        &mut stderr,
    )
    .await;
    assert_eq!(code, 1);
    assert_ne!(stdout.0, b"");
    assert_eq!(
        String::from_utf8(stderr).unwrap(),
        "error: command output: flush failed\n"
    );
}

#[tokio::test]
async fn art_name_uses_the_selected_form_label() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let mut catalogue = catalogue().unwrap();
    let mut alternate = catalogue
        .species
        .get(1)
        .unwrap()
        .forms
        .get(1)
        .unwrap()
        .clone();
    // Use a single species to make random selection deterministic, including an alternate form.
    catalogue.species.truncate(1);
    catalogue.source.max_id = 1;
    let species = catalogue.species.first_mut().unwrap();
    species.name = "Sandshrew".into();
    alternate.key = "alola".into();
    alternate.display_name = "Alola Form".into();
    species.forms.first_mut().unwrap().display_name = "SANDSHREW".into();
    species.forms.push(alternate);
    catalogue.validate().unwrap();
    fs::write(
        store.root().join("installed/catalogue.json"),
        serde_json::to_vec(&catalogue).unwrap(),
    )
    .unwrap();
    for mode in ["auto", "ascii", "blocks"] {
        for (selection, expected) in [
            (vec!["sandshrew"], "SANDSHREW"),
            (vec!["1", "--form", "ALOLA"], "Sandshrew (Alola)"),
            (vec!["--form", "alola"], "Sandshrew (Alola)"),
            (vec![], "SANDSHREW"),
        ] {
            let mut words = vec![
                "pokington",
                "art",
                "--mode",
                mode,
                "--width",
                "original",
                "--color",
                "never",
            ];
            words.extend(selection);
            let (code, image, stderr) = invoke(&store, args(&words)).await.unwrap();
            assert_eq!((code, stderr.as_str()), (0, ""));
            assert!(image.ends_with('\n'));
            words.push("--name");
            let (code, stdout, stderr) = invoke(&store, args(&words)).await.unwrap();
            assert_eq!((code, stderr.as_str()), (0, ""));
            assert_eq!(stdout, format!("{image}{expected}\n"));
            words.push("--no-newline");
            let (code, stdout, stderr) = invoke(&store, args(&words)).await.unwrap();
            assert_eq!((code, stderr.as_str()), (0, ""));
            assert_eq!(stdout, format!("{image}{expected}"));
        }
    }
}

#[tokio::test]
async fn art_runner_reports_lookup_and_selected_png_errors_without_output() {
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    for (words, expected) in [
        (
            vec!["pokington", "art", "missing", "--name"],
            "unknown Pokémon",
        ),
        (
            vec!["pokington", "art", "Mew", "--form", "missing", "--name"],
            "available forms: original",
        ),
        (
            vec!["pokington", "art", "--form", "missing", "--name"],
            "no artwork matches",
        ),
        (
            vec!["pokington", "art", "Mew", "--name"],
            "pokington bootstrap",
        ),
        (
            vec!["pokington", "art", "Mew", "--mode", "png"],
            "pokington bootstrap",
        ),
    ] {
        let (code, stdout, stderr) = invoke(&store, args(&words)).await.unwrap();
        assert_eq!(code, 1);
        assert_eq!(stdout, "");
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains("Downloading"));
    }
    install_artwork(&store).unwrap();
    let catalogue = catalogue().unwrap();
    let reference = &catalogue
        .species
        .first()
        .unwrap()
        .forms
        .first()
        .unwrap()
        .local_artwork;
    let path = store.root().join(reference.as_str());
    fs::write(&path, b"invalid PNG").unwrap();
    for mode in ["auto", "png"] {
        let words = args(&["pokington", "art", "Mew", "--mode", mode]);
        let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
        assert_eq!((code, stdout.as_str()), (1, ""));
        assert!(
            stderr.contains("pokington bootstrap") && stderr.contains(&path.display().to_string())
        );
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::new(2, 2))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    fs::write(path, bytes.get_ref()).unwrap();
    for mode in ["auto", "markdown"] {
        let words = args(&["pokington", "art", "Mew", "--mode", mode]);
        let (code, stdout, stderr) = invoke(&store, words).await.unwrap();
        assert_eq!((code, stdout.as_str()), (1, ""));
        assert!(stderr.contains("fully transparent") && stderr.contains("pokington bootstrap"));
    }
}

#[tokio::test]
async fn terminal_context_selects_blocks_and_limits_automatic_color_depth() {
    use pokington::{art::Geometry, terminal::Terminal, text_art::Depth};
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    for (unicode, depth, expected_escape) in [
        (true, Depth::Ansi16, "\x1b[97m"),
        (true, Depth::Ansi256, "\x1b[38;5;231m"),
        (false, Depth::None, ""),
    ] {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = command::run(
            ["pokington", "art", "Mew", "--width", "4"],
            || {
                Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(1))
                    .with_terminal(Terminal {
                        geometry: Geometry::default(),
                        is_terminal: true,
                        unicode,
                        depth,
                    })
                    .with_picker(ratatui_image::picker::Picker::halfblocks()))
            },
            &mut stdout,
            &mut stderr,
        )
        .await;
        assert_eq!(code, 0);
        assert_eq!(stderr, b"");
        let text = String::from_utf8(stdout).unwrap();
        if unicode {
            assert!(text.contains('▀'));
        } else {
            assert_eq!(text, "@@@@\n".repeat(2));
        }
        assert!(text.contains(expected_escape));
    }
}

#[tokio::test]
async fn terminal_metadata_child() {
    let Some(path) = std::env::var_os("POKINGTON_TEST_ART_STORE") else {
        return;
    };
    let store = Store::at(PathBuf::from(path)).unwrap();
    let code = command::run(
        [
            "pokington",
            "art",
            "Mew",
            "--mode",
            "ascii",
            "--width",
            "8",
            "--color",
            "never",
        ],
        || Ok(Runtime::new(store, StdRng::seed_from_u64(1))),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .await;
    assert_eq!(code, 0);
}

#[test]
fn runner_uses_reported_cell_proportions_without_querying_input() {
    use nix::pty::{Winsize, openpty};
    use std::{fs::File, io::Read, process::Stdio};
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    for (cell_width, cell_height, rows) in [(8_u16, 16_u16, 4), (12, 12, 8)] {
        let pty = openpty(
            Some(&Winsize {
                ws_col: 80,
                ws_row: 24,
                ws_xpixel: 80 * cell_width,
                ws_ypixel: 24 * cell_height,
            }),
            None,
        )
        .unwrap();
        let mut master = File::from(pty.master);
        let slave = File::from(pty.slave);
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            // Drain while the slave is open; macOS can discard unread bytes at its last close.
            if let Err(error) = master.read_to_end(&mut bytes) {
                assert_eq!(error.raw_os_error(), Some(5));
            }
            bytes
        });
        let output = Command::new(std::env::current_exe().unwrap())
            .env("POKINGTON_TEST_ART_STORE", store.root())
            .env("TERM", "dumb")
            .args([
                "--exact",
                "terminal_metadata_child",
                "--quiet",
                "--nocapture",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::from(slave))
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        let bytes = reader.join().unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(
            text.lines().filter(|line| *line == "@@@@@@@@").count(),
            rows,
            "{text}"
        );
        assert!(!text.contains('\x1b'));
    }
}

#[tokio::test]
async fn native_modes_use_library_protocol_and_explicit_text_bypasses_it() {
    use pokington::terminal::Terminal;
    use ratatui_image::picker::{Picker, ProtocolType};
    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    for protocol in [
        ProtocolType::Kitty,
        ProtocolType::Sixel,
        ProtocolType::Iterm2,
    ] {
        for mode in ["auto", "img", "ascii", "blocks"] {
            let mut picker = Picker::halfblocks();
            picker.set_protocol_type(protocol);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = command::run(
                [
                    "pokington",
                    "art",
                    "Mew",
                    "--mode",
                    mode,
                    "--width",
                    "original",
                    "--color",
                    "never",
                    "--name",
                    "--no-newline",
                ],
                || {
                    Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(1))
                        .with_terminal(Terminal {
                            is_terminal: true,
                            unicode: true,
                            ..Terminal::default()
                        })
                        .with_picker(picker))
                },
                &mut stdout,
                &mut stderr,
            )
            .await;
            assert_eq!(code, 0);
            assert_eq!(stderr, b"");
            let text = String::from_utf8(stdout).unwrap();
            assert!(text.ends_with("Mew (Charizard)"), "{text}");
            if mode == "auto" || mode == "img" {
                assert!(text.contains('\x1b'));
                assert!(!text.contains("\x1b[?1049"));
            } else {
                assert!(!text.contains('\x1b'));
            }
        }
    }
    let (code, stdout, stderr) =
        invoke(&store, args(&["pokington", "art", "Mew", "--mode", "img"]))
            .await
            .unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(
        stderr.contains("terminal stdin and stdout")
            && stderr.contains("--mode auto, blocks, or ascii")
    );
}

#[tokio::test]
async fn explicit_native_protocol_overrides_picker_selection() {
    use ratatui_image::picker::{Picker, ProtocolType};

    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    let cases = [
        ("kitty", "\x1b_G", ProtocolType::Halfblocks),
        ("sixel", ";0q\"", ProtocolType::Kitty),
        ("iterm2", "\x1b]1337;File=", ProtocolType::Sixel),
    ];
    for (protocol, marker, detected) in cases {
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(detected);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = command::run(
            [
                "pokington",
                "art",
                "Mew",
                "--mode",
                "img",
                "--protocol",
                protocol,
                "--width",
                "original",
            ],
            || {
                Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(1))
                    .with_terminal(Terminal {
                        is_terminal: true,
                        ..Terminal::default()
                    })
                    .with_picker(picker))
            },
            &mut stdout,
            &mut stderr,
        )
        .await;
        assert_eq!(code, 0, "{protocol}: {}", String::from_utf8_lossy(&stderr));
        assert_eq!(stderr, b"");
        let text = String::from_utf8(stdout).unwrap();
        for (_, candidate, _) in cases {
            assert_eq!(text.contains(candidate), candidate == marker, "{protocol}");
        }
    }

    let (code, stdout, stderr) = invoke(
        &store,
        args(&[
            "pokington",
            "art",
            "Mew",
            "--mode",
            "img",
            "--protocol",
            "kitty",
        ]),
    )
    .await
    .unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.contains("terminal stdin and stdout"));
}

#[tokio::test]
async fn zellij_placement_requires_kitty_detection_or_an_explicit_kitty_override() {
    use pokington::inline_image::KittyPlacement;
    use ratatui_image::picker::{Picker, ProtocolType};

    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    for placement in [KittyPlacement::Unicode, KittyPlacement::Standard] {
        for (protocol, mode, forced, marker) in [
            (ProtocolType::Kitty, "auto", None, "a=p"),
            (ProtocolType::Halfblocks, "auto", None, "█"),
            (ProtocolType::Sixel, "auto", None, ";0q\""),
            (ProtocolType::Iterm2, "auto", None, "\x1b]1337;File="),
            (ProtocolType::Halfblocks, "img", Some("kitty"), "a=p"),
            (ProtocolType::Kitty, "img", Some("sixel"), ";0q\""),
            (ProtocolType::Kitty, "ascii", None, "@"),
        ] {
            let mut picker = Picker::halfblocks();
            picker.set_protocol_type(protocol);
            let mut words = vec![
                "pokington",
                "art",
                "Mew",
                "--mode",
                mode,
                "--width",
                "original",
                "--color",
                "never",
            ];
            if let Some(forced) = forced {
                words.extend(["--protocol", forced]);
            }
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = command::run(
                words,
                || {
                    Ok(Runtime::new(store.clone(), StdRng::seed_from_u64(1))
                        .with_terminal(Terminal {
                            is_terminal: true,
                            unicode: true,
                            ..Terminal::default()
                        })
                        .with_picker(picker)
                        .with_kitty_placement(placement))
                },
                &mut stdout,
                &mut stderr,
            )
            .await;
            assert_eq!(
                code,
                0,
                "{placement:?} {protocol:?} {mode}: {}",
                String::from_utf8_lossy(&stderr)
            );
            assert_eq!(stderr, b"");
            let text = String::from_utf8(stdout).unwrap();
            let kitty = marker == "a=p";
            assert_eq!(
                text.contains("a=p"),
                kitty && placement == KittyPlacement::Standard
            );
            assert_eq!(
                text.contains("U=1"),
                kitty && placement == KittyPlacement::Unicode
            );
            if !kitty {
                assert!(text.contains(marker), "{protocol:?}: {text}");
            }
        }
    }
}

#[tokio::test]
async fn zellij_stdio_child() {
    let Some(path) = std::env::var_os("POKINGTON_TEST_ZELLIJ_STORE") else {
        return;
    };
    let code = command::run(
        [
            "pokington",
            "art",
            "Mew",
            "--width",
            "original",
            "--color",
            "never",
            "--name",
        ],
        || {
            Ok(Runtime::new(
                Store::at(PathBuf::from(path))?,
                StdRng::seed_from_u64(1),
            ))
        },
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .await;
    assert_eq!(code, 0);
}

#[test]
fn zellij_stdio_combines_real_stream_checks_environment_and_capability_queries() {
    use nix::pty::{Winsize, openpty};
    use std::{
        fs::File,
        io::{Read, Write},
        process::Stdio,
    };

    let temp = Temp::new().unwrap();
    let store = temp.install().unwrap();
    install_artwork(&store).unwrap();
    for kitty in [true, false] {
        let pty = openpty(
            Some(&Winsize {
                ws_col: 80,
                ws_row: 24,
                ws_xpixel: 800,
                ws_ypixel: 480,
            }),
            None,
        )
        .unwrap();
        let mut master = File::from(pty.master);
        let slave = File::from(pty.slave);
        let mut before = rustix::termios::tcgetattr(&slave).unwrap();
        let input = slave.try_clone().unwrap();
        let output = slave.try_clone().unwrap();
        let peer = std::thread::spawn(move || {
            let mut captured = Vec::new();
            let mut replied = false;
            let mut buffer = [0; 8192];
            loop {
                match master.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        captured.extend_from_slice(&buffer[..count]);
                        if !replied && captured.windows(4).any(|part| part == b"\x1b[5n") {
                            if kitty {
                                master.write_all(b"\x1b_Gi=31;OK\x1b\\").unwrap();
                            }
                            master.write_all(b"\x1b[6;20;10t\x1b[0n").unwrap();
                            replied = true;
                        }
                    }
                    Err(error) if error.raw_os_error() == Some(5) => break,
                    Err(error) => panic!("terminal peer: {error}"),
                }
            }
            captured
        });
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "zellij_stdio_child", "--quiet", "--nocapture"])
            .env("POKINGTON_TEST_ZELLIJ_STORE", store.root())
            .env("ZELLIJ", "0")
            .env("TERM", "xterm-256color")
            .env("TERM_PROGRAM", "unrecognised-client")
            .env("LANG", "en_US.UTF-8")
            .env("LC_ALL", "en_US.UTF-8")
            .env_remove("TMUX")
            .env_remove("STY")
            .env_remove("WEZTERM_EXECUTABLE")
            .env_remove("KONSOLE_VERSION")
            .env_remove("LC_TERMINAL")
            .stdin(Stdio::from(input))
            .stdout(Stdio::from(output))
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let mut after = rustix::termios::tcgetattr(&slave).unwrap();
        // PENDIN records kernel input reprocessing rather than an application setting.
        before
            .local_modes
            .remove(rustix::termios::LocalModes::PENDIN);
        after
            .local_modes
            .remove(rustix::termios::LocalModes::PENDIN);
        assert_eq!(after.local_modes, before.local_modes);
        assert_eq!(after.input_modes, before.input_modes);
        assert_eq!(after.output_modes, before.output_modes);
        assert_eq!(after.control_modes, before.control_modes);
        drop(slave);
        let captured = peer.join().unwrap();
        let text = String::from_utf8(captured).unwrap();
        assert!(
            result.status.success(),
            "{}\n{text}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(text.contains("\x1b[5n"));
        assert_eq!(text.contains("a=p"), kitty, "{text}");
        assert!(!text.contains("U=1") && !text.contains('\u{10eeee}'));
        assert!(text.contains("Mew (Charizard)"));
        if !kitty {
            assert!(text.contains('█'));
        }
    }
}
