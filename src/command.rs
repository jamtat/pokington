//! Command parsing, constrained species selection, and the shared bootstrap lifecycle.

use std::{ffi::OsString, fmt, fs, io::Write, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use rand::{Rng, seq::SliceRandom};
use ratatui_image::picker::ProtocolType;

use crate::{
    art::{self, ArtError, Color, Mode, Width},
    bootstrap::{Bootstrap, BootstrapError},
    catalogue::Catalogue,
    store::{Store, StoreError},
    terminal::Terminal,
};

#[derive(Parser)]
#[command(
    version,
    about = "Choose Pokémon names and display locally installed artwork"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

impl Cli {
    fn validate(self) -> Result<Self, clap::Error> {
        if matches!(
            self.command,
            Command::Art {
                mode,
                protocol: Some(_),
                ..
            } if mode != Mode::Img
        ) {
            return Err(Self::command().error(
                clap::error::ErrorKind::ArgumentConflict,
                "--protocol requires --mode img",
            ));
        }
        if matches!(
            self.command,
            Command::Art {
                mode: Mode::Png | Mode::Markdown,
                show_name: true,
                ..
            }
        ) {
            return Err(Self::command().error(
                clap::error::ErrorKind::ArgumentConflict,
                "--name cannot be used with --mode png or --mode markdown",
            ));
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum NativeProtocol {
    Kitty,
    Sixel,
    Iterm2,
}

impl From<NativeProtocol> for ProtocolType {
    fn from(protocol: NativeProtocol) -> Self {
        match protocol {
            NativeProtocol::Kitty => Self::Kitty,
            NativeProtocol::Sixel => Self::Sixel,
            NativeProtocol::Iterm2 => Self::Iterm2,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Display or export an original or alternate-form illustration.
    Art {
        name: Option<String>,
        /// Exclude an exact species name, ignoring case. May be repeated.
        #[arg(short, long, value_name = "NAME")]
        exclude: Vec<String>,
        /// Exclude species names occurring in this UTF-8 file, ignoring case. May be repeated.
        #[arg(long, value_name = "FILE")]
        exclude_file: Vec<PathBuf>,
        /// Print the Pokémon's form display name below terminal artwork.
        #[arg(long = "name")]
        show_name: bool,
        /// Omit the newline after the printed name. Requires --name.
        #[arg(long, requires = "show_name")]
        no_newline: bool,
        #[arg(long)]
        form: Option<String>,
        /// Select terminal rendering, raw PNG, or embedded Markdown.
        #[arg(long, value_enum, default_value_t)]
        mode: Mode,
        /// Force a native image protocol. Requires --mode img.
        #[arg(long, value_enum)]
        protocol: Option<NativeProtocol>,
        /// Pixels for PNG and Markdown, columns for terminal output. Exports default to original.
        #[arg(long, value_name = "N|original")]
        width: Option<Width>,
        /// Select colour for ASCII and Unicode blocks.
        #[arg(long, value_enum, default_value_t)]
        color: Color,
    },
    /// Choose distinct original species names uniformly at random.
    Choose {
        #[arg(short, long)]
        count: usize,
        /// Exclude an exact species name, ignoring case. May be repeated.
        #[arg(short, long, value_name = "NAME")]
        exclude: Vec<String>,
        /// Exclude names occurring anywhere in these UTF-8 files, ignoring case.
        files: Vec<PathBuf>,
    },
    /// Refresh the catalogue and download missing artwork.
    Bootstrap {
        /// Redownload all artwork, including already downloaded files.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug)]
pub enum CommandError {
    Art(ArtError),
    ExcludedSpecies(String),
    Store(StoreError),
    Bootstrap(BootstrapError),
    File {
        path: PathBuf,
        source: std::io::Error,
    },
    Insufficient {
        requested: usize,
        available: usize,
    },
    Output(std::io::Error),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Art(error) => error.fmt(f),
            Self::ExcludedSpecies(name) => write!(f, "Pokémon is excluded: {name}"),
            Self::Store(error) => error.fmt(f),
            Self::Bootstrap(error) => error.fmt(f),
            Self::File { path, source } => write!(f, "exclusion file {}: {source}", path.display()),
            Self::Insufficient {
                requested,
                available,
            } => write!(
                f,
                "cannot choose {requested} Pokémon: only {available} eligible species remain"
            ),
            Self::Output(error) => write!(f, "command output: {error}"),
        }
    }
}
impl std::error::Error for CommandError {}
impl From<ArtError> for CommandError {
    fn from(value: ArtError) -> Self {
        Self::Art(value)
    }
}
impl From<StoreError> for CommandError {
    fn from(value: StoreError) -> Self {
        Self::Store(value)
    }
}
impl From<BootstrapError> for CommandError {
    fn from(value: BootstrapError) -> Self {
        Self::Bootstrap(value)
    }
}

/// Read every file before selection, including when the requested count is zero.
///
/// # Errors
/// Returns an error identifying any unreadable or invalid UTF-8 file.
pub fn exclusion_text(files: &[PathBuf]) -> Result<Vec<String>, CommandError> {
    files
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map(|text| text.to_lowercase())
                .map_err(|source| CommandError::File {
                    path: path.clone(),
                    source,
                })
        })
        .collect()
}

struct Exclusions<'a> {
    names: Vec<String>,
    file_text: &'a [String],
}

impl<'a> Exclusions<'a> {
    fn new(names: &[String], file_text: &'a [String]) -> Self {
        Self {
            names: names.iter().map(|name| name.to_lowercase()).collect(),
            file_text,
        }
    }

    fn permits(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        !self.names.contains(&name) && !self.file_text.iter().any(|text| text.contains(&name))
    }
}

/// Sample species names without replacement; forms never add selection entries.
/// File contents must already be lowercase, as returned by `exclusion_text`.
///
/// # Errors
/// Returns an error when fewer eligible species remain than requested.
pub fn choose<'a>(
    catalogue: &'a Catalogue,
    count: usize,
    exclude: &[String],
    file_text: &[String],
    rng: &mut impl Rng,
) -> Result<Vec<&'a str>, CommandError> {
    let exclusions = Exclusions::new(exclude, file_text);
    let mut candidates: Vec<_> = catalogue
        .species
        .iter()
        .filter(|species| exclusions.permits(&species.name))
        .map(|species| species.name.as_str())
        .collect();
    if count > candidates.len() {
        return Err(CommandError::Insufficient {
            requested: count,
            available: candidates.len(),
        });
    }
    // A uniform shuffle followed by truncation gives every distinct ordered sample equal probability.
    candidates.shuffle(rng);
    candidates.truncate(count);
    Ok(candidates)
}

/// Dependencies are injected for isolated stores, local HTTP fixtures, and seeded sampling.
pub struct Runtime<R> {
    store: Store,
    bootstrap: Option<Bootstrap>,
    rng: R,
    terminal: Terminal,
    picker: Option<ratatui_image::picker::Picker>,
    kitty_placement: crate::inline_image::KittyPlacement,
}
impl<R: Rng + Send> Runtime<R> {
    #[must_use]
    pub fn new(store: Store, rng: R) -> Self {
        Self {
            store,
            bootstrap: None,
            rng,
            terminal: Terminal::from_stdio(),
            picker: None,
            kitty_placement: crate::inline_image::KittyPlacement::from_env(),
        }
    }

    #[must_use]
    pub const fn with_terminal(mut self, terminal: Terminal) -> Self {
        self.terminal = terminal;
        self
    }

    #[must_use]
    pub fn with_picker(mut self, picker: ratatui_image::picker::Picker) -> Self {
        self.picker = Some(picker);
        self
    }

    #[must_use]
    pub const fn with_kitty_placement(
        mut self,
        placement: crate::inline_image::KittyPlacement,
    ) -> Self {
        self.kitty_placement = placement;
        self
    }

    #[must_use]
    pub fn with_bootstrap(mut self, bootstrap: Bootstrap) -> Self {
        self.bootstrap = Some(bootstrap);
        self
    }

    fn native_frame(
        &self,
        image: &image::RgbaImage,
        width: Width,
        mode: Mode,
        protocol: Option<NativeProtocol>,
    ) -> std::io::Result<Option<crate::inline_image::NativeFrame>> {
        use std::io::{Error, ErrorKind};
        if mode != Mode::Img
            && (mode != Mode::Auto
                || (!self.terminal.unicode && self.terminal.depth == crate::text_art::Depth::None))
        {
            return Ok(None);
        }
        let mut picker = self.picker.clone().map_or_else(
            || {
                if self.terminal.is_terminal {
                    crate::inline_image::query_picker()
                } else {
                    Err(Error::new(
                        ErrorKind::Unsupported,
                        "native images require terminal stdin and stdout",
                    ))
                }
            },
            Ok,
        );
        if let (Ok(picker), Some(protocol)) = (&mut picker, protocol) {
            picker.set_protocol_type(protocol.into());
        }
        match picker {
            Ok(picker) if picker.protocol_type() != ProtocolType::Halfblocks => {
                match crate::inline_image::NativeFrame::render_with_placement(
                    image,
                    width,
                    self.terminal.geometry,
                    &picker,
                    self.kitty_placement,
                ) {
                    Ok(frame) => Ok(Some(frame)),
                    Err(error) if mode == Mode::Auto && error.kind() == ErrorKind::Unsupported => {
                        Ok(None)
                    }
                    Err(error) => Err(error),
                }
            }
            result if mode == Mode::Img => {
                let reason = result
                    .err()
                    .map_or_else(|| "no detected image protocol".into(), |e| e.to_string());
                Err(Error::new(
                    ErrorKind::Unsupported,
                    format!(
                        "native image unavailable: {reason}; use --mode auto, blocks, or ascii"
                    ),
                ))
            }
            _ => Ok(None),
        }
    }

    async fn execute(
        &mut self,
        command: Command,
        stdout: &mut (impl Write + Send),
        stderr: &mut (impl Write + Send),
    ) -> Result<(), CommandError> {
        match command {
            Command::Art {
                name,
                exclude,
                exclude_file,
                show_name,
                no_newline,
                form,
                mode,
                protocol,
                width,
                color,
            } => {
                let text = exclusion_text(&exclude_file)?;
                let exclusions = Exclusions::new(&exclude, &text);
                let mut catalogue = catalogue(&self.store, self.bootstrap.as_ref(), stderr).await?;
                if name.is_none() {
                    catalogue
                        .species
                        .retain(|species| exclusions.permits(&species.name));
                }
                let (species, selected) =
                    art::select(&catalogue, name.as_deref(), form.as_deref(), &mut self.rng)?;
                if !exclusions.permits(&species.name) {
                    return Err(CommandError::ExcludedSpecies(species.name.clone()));
                }
                let bytes = self.store.read_artwork(&selected.local_artwork)?;
                let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                    .map_err(|error| StoreError::RepairRequired {
                        path: self.store.root().join(selected.local_artwork.as_str()),
                        reason: error.to_string(),
                    })?
                    .into_rgba8();
                if matches!(mode, Mode::Png | Mode::Markdown) {
                    let png = art::encode_png(&image, width.unwrap_or(Width::Original))
                        .map_err(|error| image_error(&self.store, selected, error))?;
                    let output = if mode == Mode::Markdown {
                        art::markdown_image(&art::display_name(species, selected), &png)
                            .into_bytes()
                    } else {
                        png
                    };
                    return stdout
                        .write_all(&output)
                        .and_then(|()| stdout.flush())
                        .map_err(CommandError::Output);
                }
                if let Some(frame) = self
                    .native_frame(&image, width.unwrap_or_default(), mode, protocol)
                    .map_err(|error| image_error(&self.store, selected, error))?
                {
                    frame.write_to(stdout).map_err(CommandError::Output)?;
                } else {
                    let blocks = mode == Mode::Blocks
                        || (mode == Mode::Auto
                            && self.terminal.is_terminal
                            && self.terminal.unicode);
                    let prepared = art::prepare(
                        &image,
                        width.unwrap_or_default(),
                        self.terminal.geometry,
                        blocks,
                    )
                    .map_err(|error| image_error(&self.store, selected, error))?;
                    let text =
                        crate::text_art::render(&prepared, blocks, self.terminal.color(color));
                    stdout
                        .write_all(text.as_bytes())
                        .map_err(CommandError::Output)?;
                }
                if show_name {
                    let display_name = art::display_name(species, selected);
                    let ending = if no_newline { "" } else { "\n" };
                    write!(stdout, "{display_name}{ending}").map_err(CommandError::Output)?;
                }
            }
            Command::Choose {
                count,
                exclude,
                files,
            } => {
                let text = exclusion_text(&files)?;
                let catalogue = catalogue(&self.store, self.bootstrap.as_ref(), stderr).await?;
                let names = choose(&catalogue, count, &exclude, &text, &mut self.rng)?;
                for name in names {
                    writeln!(stdout, "{name}").map_err(CommandError::Output)?;
                }
            }
            Command::Bootstrap { force } => {
                bootstrap(&self.store, self.bootstrap.as_ref(), force, stderr).await?;
            }
        }
        Ok(())
    }
}

fn image_error(
    store: &Store,
    form: &crate::catalogue::Form,
    error: std::io::Error,
) -> CommandError {
    if error.kind() == std::io::ErrorKind::InvalidData {
        CommandError::Store(StoreError::RepairRequired {
            path: store.root().join(form.local_artwork.as_str()),
            reason: error.to_string(),
        })
    } else {
        CommandError::Art(ArtError::from(error))
    }
}

async fn catalogue(
    store: &Store,
    source: Option<&Bootstrap>,
    stderr: &mut (impl Write + Send),
) -> Result<Catalogue, CommandError> {
    match store.load_active()? {
        Some(catalogue) => Ok(catalogue),
        None => bootstrap(store, source, false, stderr).await,
    }
}

async fn bootstrap(
    store: &Store,
    source: Option<&Bootstrap>,
    force: bool,
    stderr: &mut (impl Write + Send),
) -> Result<Catalogue, CommandError> {
    let bootstrap = match source {
        Some(bootstrap) => bootstrap.clone(),
        None => Bootstrap::new()?,
    };
    Ok(bootstrap.run(store, force, stderr).await?)
}

/// Parse and run the product commands, returning their process exit status.
///
/// The factory is called only after parsing succeeds, so help, version, and invalid
/// arguments cannot access the store or create an HTTP client. Diagnostics use stderr.
pub async fn run<I, T, R>(
    args: I,
    runtime: impl FnOnce() -> Result<Runtime<R>, StoreError> + Send,
    stdout: &mut (impl Write + Send),
    stderr: &mut (impl Write + Send),
) -> u8
where
    I: IntoIterator<Item = T> + Send,
    T: Into<OsString> + Clone,
    R: Rng + Send,
{
    let cli = match Cli::try_parse_from(args).and_then(Cli::validate) {
        Ok(cli) => cli,
        Err(error) => {
            let code = if error.use_stderr() { 2 } else { 0 };
            let result = if error.use_stderr() {
                write!(stderr, "{error}")
            } else {
                write!(stdout, "{error}")
            };
            return if result.is_ok() { code } else { 1 };
        }
    };
    let result = match runtime() {
        Ok(mut runtime) => runtime.execute(cli.command, stdout, stderr).await,
        Err(error) => Err(CommandError::Store(error)),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(stderr, "error: {error}");
            1
        }
    }
}
