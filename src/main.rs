mod cli;
mod guide;
mod policy;

use drft::compose;
use drft::config;
use drft::edges;
use drft::graphs;
use drft::hints::{Hint, Hints};
use drft::impact;
use drft::layout;
use drft::lock;
use drft::nodes;
use drft::projection;
use drft::rules;
use drft::sources;
use drft::usage::event::{
    Availability, Command as UsageCommand, Completion as UsageCompletion, FindingCoverage,
    HintRoute, HintSuppression, OutputMode as UsageOutputMode, RequestedFormat, ResultSizes,
    UnavailableReason,
};
use drft::usage::lifecycle::Invocation;

use anyhow::{Context, Result};
use clap::Parser;
use std::fmt::Write as _;
use std::io::{IsTerminal as _, Read as _};
use std::path::Path;

#[cfg(windows)]
use std::ffi::{OsStr, OsString};

use cli::{Cli, ColorChoice, Commands, Depth, Direction, OutputFormat};
use config::{Config, RuleSeverity};
use policy::{ExitStatus, OutputMode};

fn use_color(choice: ColorChoice, format: OutputFormat) -> bool {
    // Never colorize JSON output
    if !OutputMode::Envelope.allows_color(format) {
        return false;
    }
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => std::io::IsTerminal::is_terminal(&std::io::stdout()),
    }
}

/// Hints ride stderr, so the terminal check is on stderr rather than stdout — a
/// piped result with an attached terminal still gets color. Unlike [`use_color`]
/// this ignores `--format`: what it governs is always a text hint, never JSON.
fn use_color_stderr(choice: ColorChoice) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => std::io::IsTerminal::is_terminal(&std::io::stderr()),
    }
}

/// Rendered bytes at which a projection is worth flagging — roughly 16k tokens,
/// where reading the graph starts competing for context with the task the
/// reading was meant to serve.
///
/// Measured after rendering, so it is exact and costs nothing; estimating a
/// projection's size *before* building it is a different problem.
const LARGE_PROJECTION_BYTES: usize = 64 * 1024;

/// The move that narrows a read verb: it takes a selector and both filters.
const NARROW_WITH_SELECTOR: &str =
    "narrow it with a selector, or with --namespace / --field to project fewer keys per node";

/// The move for the whole-graph verbs, which take neither — `drft graph` and
/// `drft impact` have no selector to scope, so pointing at one would be a `next`
/// the reader cannot act on.
const NARROW_WITH_READ_VERB: &str = "read a slice instead — `drft nodes <selector>` or `drft edges <selector>` \
     project the same graph scoped to what you need";

struct ProjectionOptions<'a> {
    count: usize,
    unit: &'a str,
    next: &'a str,
    max_bytes: Option<usize>,
    controls: &'a str,
}

struct RunContext<'a> {
    graph_root: &'a Path,
    config: &'a Config,
    /// False for a run with `--config`, which never reads or writes a baseline.
    keeps_baseline: bool,
    hints: &'a mut Hints,
    invocation: &'a mut Invocation,
}

/// Flag a projection large enough to crowd its reader. Reports both numbers:
/// a byte count alone is opaque, and a node count alone does not say how much
/// output it became. `next` varies by command — the flags that narrow a read
/// verb do not exist on `graph` or `impact`.
fn large_projection_hint(count: usize, unit: &str, bytes: usize, next: &str) -> Option<Hint> {
    (bytes >= LARGE_PROJECTION_BYTES).then(|| {
        Hint::new(
            "large-projection",
            format!("{count} {unit} rendered to {}KB of output", bytes / 1024),
        )
        .with_next(next)
    })
}

/// Attach the run's hints to a result document under `hints`, and record that
/// they reached the reader. The key is always present, empty included, so a
/// consumer can read `.hints[]` without a guard.
fn attach_hints(
    document: &mut serde_json::Value,
    hints: &mut Hints,
    invocation: &mut Invocation,
) -> Result<()> {
    let obj = document
        .as_object_mut()
        .context("a result document must be a JSON object to carry hints")?;
    obj.insert(
        policy::HINTS_FIELD.to_string(),
        serde_json::to_value(&*hints)?,
    );
    hints.mark_delivered();
    invocation.observe_hints_embedded();
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("stdout reader closed")]
struct ClosedStdout;

/// A path operand that names no node. `node` is the graph key the operand
/// normalizes to, or the operand as written when it has none, so two spellings
/// of one path are one miss.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct NotFound {
    node: String,
    message: String,
}

/// Resolve every operand in order before reporting any failure, so one error
/// names each operand that failed rather than only the first: a caller who
/// passed several learns everything to fix in one call.
fn resolve_each<T>(results: impl IntoIterator<Item = Result<T>>) -> Result<Vec<T>> {
    let mut resolved = Vec::new();
    let mut errors = Vec::new();
    for result in results {
        match result {
            Ok(value) => resolved.push(value),
            Err(error) => errors.push(error),
        }
    }
    match operand_error(errors) {
        Some(error) => Err(error),
        None => Ok(resolved),
    }
}

/// One error for every operand that failed, each in the words it would have
/// alone, in operand order. A path given twice, however spelled, is one mistake
/// and is named once. A lone failure is returned as it was.
fn operand_error(errors: Vec<anyhow::Error>) -> Option<anyhow::Error> {
    let mut named: Vec<String> = Vec::new();
    let mut errors: Vec<anyhow::Error> = errors
        .into_iter()
        .filter(|error| match error.downcast_ref::<NotFound>() {
            Some(miss) if named.contains(&miss.node) => false,
            Some(miss) => {
                named.push(miss.node.clone());
                true
            }
            None => true,
        })
        .collect();
    match errors.len() {
        0 | 1 => errors.pop(),
        _ => Some(anyhow::anyhow!(
            errors
                .iter()
                .map(|error| format!("{error:#}"))
                .collect::<Vec<_>>()
                .join("; ")
        )),
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct OutputBudgetExceeded {
    message: String,
    json: bool,
}

/// Write rendered output to stdout, stopping the command when its reader closes.
///
/// `println!` panics on a broken pipe, so `drft … | head` aborts with exit 101.
/// A distinct error stops result production before command-specific exit status or
/// pending hints can turn the reader's choice into a failure on stderr.
fn write_stdout(text: &str, mode: UsageOutputMode, invocation: &mut Invocation) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    match invocation.write_stdout(&mut stdout, mode, text.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Err(ClosedStdout.into()),
        other => other.map_err(Into::into),
    }
}

fn write_stdout_line(line: &str, mode: UsageOutputMode, invocation: &mut Invocation) -> Result<()> {
    write_stdout(&format!("{line}\n"), mode, invocation)
}

fn write_stderr(arguments: std::fmt::Arguments<'_>, invocation: &mut Invocation) {
    let mut stderr = std::io::stderr().lock();
    invocation
        .write_stderr(&mut stderr, arguments)
        .unwrap_or_else(|error| panic!("failed printing to stderr: {error}"));
}

fn enforce_output_budget(
    rendered: &str,
    max_bytes: Option<usize>,
    controls: &str,
    json: bool,
    invocation: &mut Invocation,
) -> Result<()> {
    refuse_over_budget(
        rendered.len(),
        max_bytes,
        controls,
        json,
        || Ok(0),
        invocation,
    )
}

/// The budget check for a JSON result document carrying the run's hints.
///
/// Hints are part of the document, so they count toward the budget. A refusal
/// says how many bytes they added and whether the result fits without them:
/// otherwise a hint's bytes read as the result's own, and a caller narrows the
/// result when what pushed it over was whatever raised the hint.
fn enforce_document_budget(
    rendered: &str,
    document: &serde_json::Value,
    options: &ProjectionOptions<'_>,
    invocation: &mut Invocation,
) -> Result<()> {
    let hint_bytes = || -> Result<usize> {
        match document.get(policy::HINTS_FIELD) {
            Some(serde_json::Value::Array(hints)) if !hints.is_empty() => {
                let mut bare = document.clone();
                bare[policy::HINTS_FIELD] = serde_json::Value::Array(Vec::new());
                let without = serde_json::to_string_pretty(&bare)?.len() + 1;
                Ok(rendered.len().saturating_sub(without))
            }
            _ => Ok(0),
        }
    };
    refuse_over_budget(
        rendered.len(),
        options.max_bytes,
        options.controls,
        true,
        hint_bytes,
        invocation,
    )
}

/// Refuse output over `--max-bytes`. `hint_bytes` runs only on a refusal, so
/// output within budget pays nothing to count them.
fn refuse_over_budget(
    bytes: usize,
    max_bytes: Option<usize>,
    controls: &str,
    json: bool,
    hint_bytes: impl FnOnce() -> Result<usize>,
    invocation: &mut Invocation,
) -> Result<()> {
    if !policy::OUTPUT_GUARD.exceeds(bytes, max_bytes) {
        return Ok(());
    }
    let max = max_bytes.expect("an exceeded budget has a limit");
    invocation.observe_budget_refusal(bytes, max);
    let message = match hint_bytes()? {
        0 => format!("rendered output is {bytes} bytes, exceeding --max-bytes {max}; {controls}"),
        hints if bytes - hints <= max => format!(
            "rendered output is {bytes} bytes, {hints} of them in hints, exceeding --max-bytes {max}; without the hints it would fit, so resolve what raised them, or {controls}"
        ),
        hints => format!(
            "rendered output is {bytes} bytes, {hints} of them in hints, exceeding --max-bytes {max}; even without the hints it would not fit, so {controls}"
        ),
    };
    Err(OutputBudgetExceeded { message, json }.into())
}

/// Print a JSON result document carrying the run's hints, raising the
/// large-projection hint when the rendered document is big enough to warrant it.
///
/// The size is measured on the document as it would print, hints included — the
/// bytes a reader actually pays for. Adding the large-projection hint grows the
/// document a little past what was measured, which is why the threshold is a
/// rough budget rather than a promise.
fn print_json_document(
    mut document: serde_json::Value,
    hints: &mut Hints,
    invocation: &mut Invocation,
    options: ProjectionOptions<'_>,
) -> Result<()> {
    if OutputMode::Envelope.embeds_hints() {
        attach_hints(&mut document, hints, invocation)?;
    }
    let rendered = serde_json::to_string_pretty(&document)?;
    match large_projection_hint(options.count, options.unit, rendered.len(), options.next) {
        Some(hint) => {
            hints.push(hint);
            if OutputMode::Envelope.embeds_hints() {
                attach_hints(&mut document, hints, invocation)?;
            }
            let rendered = format!("{}\n", serde_json::to_string_pretty(&document)?);
            enforce_document_budget(&rendered, &document, &options, invocation)?;
            write_stdout(&rendered, UsageOutputMode::Json, invocation)?;
        }
        None => {
            let rendered = format!("{rendered}\n");
            enforce_document_budget(&rendered, &document, &options, invocation)?;
            write_stdout(&rendered, UsageOutputMode::Json, invocation)?;
        }
    }
    Ok(())
}

/// Print a text projection, raising the large-projection hint on the rendered
/// size. The hint itself lands on stderr after the command returns, so the
/// result reads first and a pipe carries only the projection.
fn print_text_projection(
    text: &str,
    hints: &mut Hints,
    invocation: &mut Invocation,
    options: ProjectionOptions<'_>,
) -> Result<()> {
    if let Some(hint) = large_projection_hint(options.count, options.unit, text.len(), options.next)
    {
        hints.push(hint);
    }
    enforce_output_budget(text, options.max_bytes, options.controls, false, invocation)?;
    write_stdout(text, UsageOutputMode::Text, invocation)
}

/// Load the config, folding its load-time advisories into the run's hints.
fn load_config(graph_root: &Path, hints: &mut Hints) -> Result<Config> {
    let mut config = Config::load(graph_root)?;
    hints.extend(std::mem::take(&mut config.hints));
    Ok(config)
}

/// Load the configuration a caller named with `--config`: a path resolved
/// against the start directory, or `-` for stdin. The start directory is the
/// graph root, and no project state under `.drft/` is read.
///
/// Refusals that depend on the parsed configuration run after its load-time
/// hints are folded in, so an error envelope still carries them.
fn load_explicit(root: &Path, spec: &Path, hints: &mut Hints) -> Result<Config> {
    let (content, source) = if spec == Path::new("-") {
        let mut stdin = std::io::stdin();
        if stdin.is_terminal() {
            anyhow::bail!("--config - reads the configuration from stdin, but stdin is a terminal");
        }
        let mut content = String::new();
        stdin
            .read_to_string(&mut content)
            .context("failed to read the configuration from stdin")?;
        // An empty file is a valid configuration. Stdin with nothing but
        // whitespace, or a byte-order mark before it, is far more often a pipe
        // that delivered nothing, such as `echo "$UNSET"`, and running on
        // defaults would answer as if it had worked.
        if content.trim_start_matches('\u{feff}').trim().is_empty() {
            anyhow::bail!("--config - read nothing but whitespace from stdin");
        }
        (content, "<stdin>".to_string())
    } else {
        let path = root.join(spec);
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        (content, spec.display().to_string())
    };
    let mut config = Config::from_explicit(&content, &source)?;
    hints.extend(std::mem::take(&mut config.hints));
    if config.requires_baseline() {
        anyhow::bail!(
            "{source} sets no-baseline = \"error\", which requires a baseline, and a run with --config keeps none; run without --config in a project with .drft/config.toml"
        );
    }
    Ok(config)
}

fn main() {
    // Owned here rather than in `try_main` so the error envelope below can carry
    // whatever was raised before the failure — a run-level advisory is often what
    // explains it.
    let mut hints = Hints::default();
    let mut invocation = Invocation::capture();
    let result = try_main(&mut hints, &mut invocation);
    let (code, completion) = match &result {
        Ok(code) => (*code, UsageCompletion::Returned),
        Err(e) if e.downcast_ref::<ClosedStdout>().is_some() => (
            ExitStatus::Success.code(),
            UsageCompletion::StdoutWriteFailed,
        ),
        Err(e) => {
            // Dispatch errors use the requested format. Clap handles its own
            // parse errors before dispatch, using its text usage-error format.
            let budget_json = e
                .downcast_ref::<OutputBudgetExceeded>()
                .is_some_and(|e| e.json);
            if wants_json_output() || budget_json {
                let err = serde_json::json!({
                    "error": format!("{e:#}"),
                    "exit_code": ExitStatus::Failure.code(),
                    "hints": &hints,
                });
                if !hints.is_empty() {
                    invocation.observe_hint_stderr_attempt(HintRoute::StderrJson);
                }
                write_stderr(
                    format_args!("{}\n", serde_json::to_string(&err).unwrap()),
                    &mut invocation,
                );
            } else {
                write_stderr(format_args!("error: {e:#}\n"), &mut invocation);
            }
            let completion = if e.downcast_ref::<OutputBudgetExceeded>().is_some() {
                UsageCompletion::OutputBudgetRefused
            } else if invocation.stdout_write_failed() {
                UsageCompletion::StdoutWriteFailed
            } else {
                UsageCompletion::CommandError
            };
            (ExitStatus::Failure.code(), completion)
        }
    };
    invocation.finish(
        code,
        completion,
        result.as_ref().err().map(|error| error.as_ref()),
        hints.as_slice(),
    );
    std::process::exit(code);
}

/// Detect `--format json` (or `--format=json`) from the raw args, before clap
/// parses. Only the value of `--format` counts — a bare `json` elsewhere (e.g. a
/// directory named `json`) does not.
fn wants_json_output() -> bool {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--format=") {
            return value == "json";
        }
        if arg == "--format" {
            return args.next().as_deref() == Some("json");
        }
    }
    false
}

fn try_main(hints: &mut Hints, invocation: &mut Invocation) -> Result<i32> {
    let cli = Cli::parse_from(invocation.argv().iter().cloned());

    // Compiled guidance is available even outside a repository or with an invalid -C.
    if let Commands::Guide { command } = cli.command {
        let document = guide::document()?;
        return match (cli.format, command) {
            (OutputFormat::Json, None) => policy::emit_json(&document, |text| {
                write_stdout(text, UsageOutputMode::Json, invocation)
            }),
            (OutputFormat::Json, Some(command)) => {
                policy::emit_json(&document.command(command)?, |text| {
                    write_stdout(text, UsageOutputMode::Json, invocation)
                })
            }
            (OutputFormat::Text, scope) => {
                let text = match scope {
                    None => guide::render_text("drft operational guide", &document.overview())?,
                    Some(command) => guide::render_text(
                        &format!("drft operational guide: {}", guide::command_name(command)),
                        &document.command(command)?,
                    )?,
                };
                write_stdout(&text, UsageOutputMode::Text, invocation)?;
                Ok(ExitStatus::Success.code())
            }
        };
    }

    let root = match &cli.directory {
        Some(dir) => std::fs::canonicalize(dir)
            .with_context(|| format!("cannot access directory: {}", dir.display()))?,
        None => std::env::current_dir()?,
    };

    // A run with --config keeps no baseline, so the two commands that exist to
    // write project state refuse before anything is read, stdin included.
    if cli.config.is_some() {
        match cli.command {
            Commands::Init => {
                anyhow::bail!("`drft init` writes .drft/config.toml, so it does not take --config")
            }
            Commands::Lock { .. } => anyhow::bail!(
                "`drft lock` writes .drft/lock.toml, and a run with --config keeps no baseline; lock from a project with .drft/config.toml, without --config"
            ),
            // One stream cannot carry both the configuration and the seeds.
            Commands::Impact { ref paths, .. }
                if cli.config.as_deref() == Some(Path::new("-"))
                    && paths.iter().any(|p| p == "-") =>
            {
                anyhow::bail!(
                    "`--config -` and `impact -` both read stdin; name the configuration as a file, or pass the seeds as arguments"
                )
            }
            _ => {}
        }
    }

    // The start directory is the project: drft reads no configuration above it.
    // `guide` returned before this point, so every command here works on a root.
    validate_root(&root)?;

    let covered = usage_command(&cli.command);
    let loaded = match (covered, &cli.config) {
        (None, _) => None,
        // Usage collection never activates: only a project's own configuration
        // can opt into it.
        (Some(_), Some(spec)) => Some((load_explicit(&root, spec, hints)?, false)),
        (Some(command), None) => {
            let config = load_config(&root, hints)?;
            invocation.activate(
                config.usage_enabled,
                config.usage_config_fingerprint.as_ref(),
                &root,
                &root,
                command,
                match cli.format {
                    OutputFormat::Text => RequestedFormat::Text,
                    OutputFormat::Json => RequestedFormat::Json,
                },
            );
            Some((config, true))
        }
    };

    let result = match &cli.command {
        Commands::Init => run_init(&root, invocation),
        Commands::Config { show_ignores } => {
            debug_assert!(*show_ignores);
            run_config_show_ignores(&root, cli.config.as_deref(), cli.format, invocation)
        }
        Commands::Lock { paths, all } => run_lock(
            &mut covered_context(&root, &loaded, hints, invocation),
            cli.format,
            paths,
            *all,
        ),
        Commands::Impact {
            paths,
            depth,
            direction,
            max_bytes,
        } => run_impact(
            &mut covered_context(&root, &loaded, hints, invocation),
            cli.format,
            paths,
            *depth,
            *direction,
            *max_bytes,
        ),
        Commands::Graph { raw, max_bytes } => run_graph(
            &mut covered_context(&root, &loaded, hints, invocation),
            *raw,
            cli.format,
            *max_bytes,
        ),
        Commands::Nodes {
            selectors,
            all: _,
            namespaces,
            fields,
            max_bytes,
        } => run_nodes(
            &mut covered_context(&root, &loaded, hints, invocation),
            cli.format,
            selectors,
            namespaces,
            fields,
            *max_bytes,
        ),
        Commands::Edges {
            selectors,
            all: _,
            namespaces,
            fields,
            max_bytes,
        } => run_edges(
            &mut covered_context(&root, &loaded, hints, invocation),
            cli.format,
            selectors,
            namespaces,
            fields,
            *max_bytes,
        ),
        Commands::Check => run_check(
            &mut covered_context(&root, &loaded, hints, invocation),
            cli.format,
            cli.color,
        ),
        Commands::Guide { .. } => unreachable!("guide dispatches before filesystem access"),
    };

    // A hint that reached nobody is worse than no hint, so delivery is tracked
    // rather than inferred: a command that printed a result document embedded its
    // hints there and is done. Everything else has to route them somewhere.
    //
    // Two commands land here. `init` prints no document at all;
    // `drft graph --format json` prints one whose root is exactly `graph`, a JGF
    // document rather than drft's own envelope, where a sibling key would cost
    // the translatability the format was chosen for.
    //
    // In JSON that leaves a stderr envelope, matching the shape the error path
    // already uses, so a consumer parsing stderr as JSON keeps working. The error
    // path itself is left alone: `main` folds the hints into its envelope, and
    // emitting here would print them twice.
    if !hints.is_empty() && !hints.delivered() {
        match cli.format {
            OutputFormat::Json if result.is_ok() => {
                let envelope = serde_json::json!({ "hints": &*hints });
                invocation.observe_hint_stderr_attempt(HintRoute::StderrJson);
                write_stderr(
                    format_args!("{}\n", serde_json::to_string(&envelope)?),
                    invocation,
                );
            }
            OutputFormat::Text
                if !matches!(
                    &result,
                    Err(e) if e.downcast_ref::<ClosedStdout>().is_some()
                        || e.downcast_ref::<OutputBudgetExceeded>()
                            .is_some_and(|e| e.json)
                ) =>
            {
                let colorize = use_color_stderr(cli.color);
                for hint in hints.as_slice() {
                    invocation.observe_hint_stderr_attempt(HintRoute::StderrText);
                    write_stderr(
                        format_args!(
                            "{}\n",
                            if colorize {
                                hint.format_text_color()
                            } else {
                                hint.format_text()
                            }
                        ),
                        invocation,
                    );
                }
            }
            _ if invocation.stdout_write_failed() => {
                invocation.observe_hint_suppression(HintSuppression::EarlierWriteFailure);
            }
            _ => {}
        }
    }

    result
}

fn usage_command(command: &Commands) -> Option<UsageCommand> {
    Some(match command {
        Commands::Check => UsageCommand::Check,
        Commands::Graph { .. } => UsageCommand::Graph,
        Commands::Nodes { .. } => UsageCommand::Nodes,
        Commands::Edges { .. } => UsageCommand::Edges,
        Commands::Impact { .. } => UsageCommand::Impact,
        Commands::Lock { .. } => UsageCommand::Lock,
        Commands::Init | Commands::Config { .. } | Commands::Guide { .. } => return None,
    })
}

fn covered_context<'a>(
    root: &'a Path,
    loaded: &'a Option<(Config, bool)>,
    hints: &'a mut Hints,
    invocation: &'a mut Invocation,
) -> RunContext<'a> {
    let (config, keeps_baseline) = loaded
        .as_ref()
        .expect("covered commands load configuration before dispatch");
    RunContext {
        graph_root: root,
        config,
        keeps_baseline: *keeps_baseline,
        hints,
        invocation,
    }
}

fn run_config_show_ignores(
    root: &Path,
    spec: Option<&Path>,
    format: OutputFormat,
    invocation: &mut Invocation,
) -> Result<i32> {
    // The configuration is validated, not used: its hints have nowhere to go in
    // a report about ignore sources.
    match spec {
        Some(spec) => {
            load_explicit(root, spec, &mut Hints::default())?;
        }
        None => {
            Config::load(root)?;
        }
    }
    let report = sources::fs::ignore_sources(root)?;

    match format {
        OutputFormat::Text => {
            let mut output = String::new();
            if report.gitignore.enabled {
                writeln!(output, "repository .gitignore: enabled")?;
                if report.gitignore.files.is_empty() {
                    writeln!(output, "  files: none found")?;
                } else {
                    writeln!(output, "  files:")?;
                    for path in &report.gitignore.files {
                        writeln!(output, "    {path}")?;
                    }
                }
            } else {
                writeln!(output, "repository .gitignore: disabled (no repository)")?;
            }
            writeln!(output, ".ignore: disabled")?;
            writeln!(
                output,
                ".git/info/exclude: {}",
                if report.git_exclude.enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            )?;
            writeln!(
                output,
                "global excludes: {}",
                if report.git_global.enabled {
                    "enabled"
                } else {
                    "disabled"
                }
            )?;
            write_stdout(&output, UsageOutputMode::Text, invocation)?;
        }
        OutputFormat::Json => {
            write_stdout_line(
                &serde_json::to_string_pretty(&report)?,
                UsageOutputMode::Json,
                invocation,
            )?;
        }
    }

    Ok(ExitStatus::Success.code())
}

fn run_init(root: &Path, _invocation: &mut Invocation) -> Result<i32> {
    layout::reject_legacy(root)?;
    let config_path = layout::config_path(root);
    if layout::current_config_exists(root)? {
        anyhow::bail!(".drft/config.toml already exists");
    }

    let state_dir = layout::state_dir(root);
    std::fs::create_dir_all(&state_dir)
        .with_context(|| format!("failed to create {}", state_dir.display()))?;

    let content = r#"# .drft/config.toml

# The graph root is this directory. fs walks every file under it, except
# .gitignore matches and these globs.
ignore = ["target/**", "node_modules/**"]

# Graphs. fs is implicit and always built. Declare the parsers you want — there
# are no defaults, so this file is the complete set.
[graphs.markdown]
parser = "markdown"
files = ["**/*.md"]

# edge_keys names the frontmatter keys whose values are derivations. Every string
# under one becomes an edge; every other field is node metadata, read with
# `drft nodes --field`. Omit it for a metadata-only graph that emits no edges.
# Values resolve relative to the declaring file, the same way that file's markdown
# links do — from docs/guide.md, write ../src/lib.rs, not src/lib.rs.
[graphs.frontmatter]
parser = "frontmatter"
files = ["**/*.md"]
edge_keys = ["sources"]

[rules]
# Built-in rules default to warn. Promote for CI:
# stale-node = "error"
# stale-edge = "error"
"#;

    std::fs::write(&config_path, content)
        .with_context(|| format!("failed to write {}", config_path.display()))?;

    Ok(ExitStatus::Success.code())
}

/// Snapshot the composed graph into `.drft/lock.toml`: node content hashes and each
/// node's outbound edge target hashes. With paths, lock only those nodes (their
/// bytes and their outbound edge targets), merging into the existing lockfile;
/// with `--all`, lock every node.
///
/// A lock is an assertion that the locked state was reviewed, so the scoped form
/// exists to make that assertion narrow enough to be true — lock what you read,
/// not whatever happens to be stale.
///
/// The whole-graph lock has to be named. Zero paths is also what the shell hands
/// over when a command substitution matches nothing, so inferring "every node"
/// from an empty argument list would turn a scoped invocation into a whole-graph
/// assertion silently, in a file that outlives the session.
fn run_lock(
    context: &mut RunContext<'_>,
    format: OutputFormat,
    paths: &[String],
    all: bool,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    debug_assert!(context.keeps_baseline, "lock refuses --config at dispatch");
    // Clap's required scope group and conflict reject ambiguous scopes before dispatch.
    // The baseline as it stands before the snapshot. Any entry that differs from
    // it under the writer lock was written by another run during this one (#182).
    let start = lock::read_quiet(graph_root);
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;
    let composed = compose::compose(&set);
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());
    let snapshot = lock::Lock::from_composed(&composed);

    // Concurrent locks take turns from reading the baseline to replacing it, so
    // each one merges into the file the previous one wrote. The snapshot stays
    // outside: taken after a wait, it would record edits made during that wait
    // as reviewed. The lock is released before reporting, so a reader slow to
    // drain stdout cannot hold up the next writer.
    let writer = lock::lock_writer(
        graph_root,
        lock::WRITER_WAIT,
        || {
            if matches!(format, OutputFormat::Text) {
                write_stderr(
                    format_args!(
                        "note: waiting for another `drft lock` to finish writing .drft/lock.toml\n"
                    ),
                    invocation,
                );
            }
        },
        hints,
    )?;

    if all {
        let locked: Vec<String> = snapshot.nodes.keys().cloned().collect();
        // Report what the rebuild removes, not just what it writes. `--all` used
        // to answer `dropped: []` unconditionally because it never read the file
        // it was replacing — so widening an `ignore` pattern and rebuilding took
        // entries out of the baseline and said nothing, which is the one silent
        // route to lost coverage this change would otherwise have left standing.
        // Read quietly: this is a rebuild, so `unparseable-lock`'s advice to run
        // `drft lock --all` would reach the caller attached to the successful run
        // of that very command.
        let previous = lock::read_quiet(graph_root);
        let dropped: Vec<String> = previous
            .as_ref()
            .map(|existing| {
                existing
                    .nodes
                    .keys()
                    .filter(|path| !snapshot.nodes.contains_key(*path))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        // An empty `dropped` must mean "nothing was dropped", not "I could not
        // tell". A rebuild over a lockfile drft cannot read discards whatever it
        // held, and reporting `[]` for that is the silent loss this report exists
        // to remove — so say the list is incomplete rather than let it read as
        // complete.
        if previous.is_none() && lock::exists(graph_root) {
            hints.push(
                Hint::new(
                    "replaced-unreadable-lock",
                    "could not be read, so the entries this rebuild discarded are not listed",
                )
                .at(layout::LOCK_FILE)
                .with_next("compare against the previous lockfile in version control"),
            );
        }
        if let Some(existing) = &previous {
            let paths: std::collections::BTreeSet<&str> = existing
                .nodes
                .keys()
                .chain(snapshot.nodes.keys())
                .map(String::as_str)
                .collect();
            refuse_superseded(lock::superseded(
                graph_root,
                start.as_ref(),
                existing,
                paths.into_iter().map(|p| (p, snapshot.nodes.get(p))),
            ))?;
        }
        // `--all` is the rebuild: afterwards the file reflects the tree. So it
        // writes whenever there is something to record, and also whenever a
        // lockfile already exists — otherwise deleting every lockable file left
        // the old entries standing, reported as `removed-node`, and unclearable
        // by the one command whose job is to rewrite the file.
        //
        // The only case it skips is a repo with nothing to baseline and no
        // lockfile yet, where writing would create a `node = []` file asserting
        // coverage of nothing.
        if !snapshot.nodes.is_empty() || lock::exists(graph_root) {
            lock::write(graph_root, &snapshot, &writer)?;
        }
        drop(writer);
        report_lock(format, all, &locked, &dropped, hints, invocation)?;
        return Ok(ExitStatus::Success.code());
    }

    // `read` returns `None` for a lockfile that is absent and for one that cannot
    // be parsed. Defaulting both to an empty baseline meant a scoped lock over a
    // corrupt lockfile silently replaced the whole file with only the paths named:
    // every other entry was gone, and the nodes behind them became unlocked leaves
    // whose loss no rule reports. Absent is the ordinary pre-lock state and is
    // fine; unreadable is not something a scoped lock can preserve, so it refuses.
    let read = lock::read(graph_root, hints)?;

    // Refuse only when the file holds entries drft cannot read.
    //
    // `read` collapses "absent" and "unparseable" into `None`, and the second is
    // the destructive one: the bytes carry a baseline, so defaulting to an empty
    // one and writing would overwrite entries that are still recoverable from the
    // file or from version control.
    //
    // A lockfile that parses to zero entries is not that case and is not refused.
    // There is nothing in it to lose, so a scoped lock over one cannot destroy
    // anything — it merges into an empty map, exactly as it does in a repo that
    // has never been locked. Refusing there blocked a legitimate sequence: a
    // scoped lock that clears the last reviewed deletion empties the file, and the
    // next scoped lock then hit a guard complaining about drft's own valid output.
    // `no-baseline` is what reports an empty baseline, at `check`, where a finding
    // can be promoted to an error.
    if read.is_none() && lock::exists(graph_root) {
        anyhow::bail!(
            ".drft/lock.toml exists but could not be parsed, so locking named paths \
             would replace a baseline drft cannot read with just those paths, \
             dropping the rest without saying so. Restore the file from version \
             control, or run `drft lock --all` to rebuild it from the current \
             tree — which asserts every node was reviewed."
        );
    }
    let mut existing = read.unwrap_or_default();

    // Resolve every path before writing any of them. A typo in the third of five
    // must not leave the first two locked: a partial lock claims some files were
    // reviewed and drops the rest without saying so, which is worse than failing.
    // A path resolves against the graph or, when its file is gone, against the
    // lockfile — so a deleted node can be named to clear its `removed-node` finding.
    let nodes = resolve_each(
        paths
            .iter()
            .map(|p| resolve_lock_node(&composed, &existing, graph_root, p, hints)),
    )?;

    // A directory is a graph node, but not a lockable one: it has no content hash
    // and no outbound edges. Refuse a no-op directory lock before changing any
    // other path in the batch. A directory key that survives in the old lockfile
    // is different — it used to be a lockable node, so naming it reviews and drops
    // that stale entry below.
    for (path, node) in paths.iter().zip(&nodes) {
        let is_directory = composed
            .nodes
            .get(node)
            .and_then(drft::model::Node::fs_type)
            == Some("directory");
        if is_directory && !snapshot.nodes.contains_key(node) && !existing.nodes.contains_key(node)
        {
            anyhow::bail!(
                "cannot lock directory node \"{}\" — directories carry no content to snapshot. Name the files you reviewed, or pass `--all` to lock every node.",
                drft::util::one_line(path)
            );
        }
    }
    refuse_superseded(lock::superseded(
        graph_root,
        start.as_ref(),
        &existing,
        nodes.iter().map(|n| (n.as_str(), snapshot.nodes.get(n))),
    ))?;

    // Make the lockfile reflect each named path's current state: re-snapshot a node
    // that carries content, and drop the entry for anything that no longer does —
    // a deleted file, or a path that has become a hash-less directory. Dropping the
    // entry for a reviewed deletion is how a `removed-node` finding is cleared.
    //
    // A directory resolves to a real node but never carries a lock entry, so it
    // reaches the `None` arm and removes a key that was never there. That used to
    // be the whole of `drft lock <dir>`: exit 0, no output, nothing written. Say
    // so rather than letting silence read as success.
    let mut locked = Vec::new();
    let mut dropped = Vec::new();
    for node in nodes {
        match snapshot.nodes.get(&node) {
            Some(entry) => {
                existing.nodes.insert(node.clone(), entry.clone());
                // Two spellings of one path are one lock. A shell substitution
                // that concatenates two diffs will name the same file twice, and
                // a count that says `locked 2 nodes` for one file is exactly the
                // kind of untrustworthy number this report exists to replace.
                if !locked.contains(&node) {
                    locked.push(node);
                }
            }
            None => {
                // Dropping the entry happens first and unconditionally. A path
                // that used to be a file and is now a directory still has a stale
                // entry to clear, and that is the reviewed-deletion case naming it
                // exists for — skipping the drop left a `removed-edge` finding
                // that nothing short of a whole-graph lock could clear.
                let was_dropped = existing.nodes.remove(&node).is_some();
                if was_dropped {
                    dropped.push(node.clone());
                }
                let fs_type = composed
                    .nodes
                    .get(&node)
                    .and_then(drft::model::Node::fs_type);
                // A node that is in the graph but carries nothing to snapshot —
                // an escaping symlink, or a file drft could not read that has no
                // entry yet — reaches the same silent `locked 0 nodes` a directory
                // used to. Same shape, same remedy: say why, rather than let
                // success stand for nothing. One that *does* have an entry takes
                // the drop above and is reported as a drop instead.
                if !was_dropped && fs_type.is_some() && fs_type != Some("directory") {
                    hints.push(
                        Hint::new(
                            "nothing-to-lock",
                            "carries no content to snapshot, so it has no lock entry",
                        )
                        .at(&node)
                        .with_next("name a file whose content drft can hash"),
                    );
                }
                if fs_type == Some("directory") {
                    // Count what could have been locked. Sub-directories carry no
                    // hash and no outbound edge, so they are never lock entries,
                    // and reporting them as "not locked" would count things that
                    // cannot be. Say what this run did rather than assert a state:
                    // a descendant locked by an earlier run is still locked, and
                    // this run simply did not touch it.
                    let prefix = format!("{node}/");
                    let beneath = snapshot
                        .nodes
                        .keys()
                        .filter(|k| k.starts_with(&prefix))
                        .count();
                    hints.push(
                        Hint::new(
                            "directory-lock",
                            format!(
                                "is a directory, which carries no content to snapshot — this run locked none of the {beneath} lockable {} beneath it",
                                if beneath == 1 { "node" } else { "nodes" },
                            ),
                        )
                        .at(&node)
                        .with_next("name the files you reviewed, or pass `--all`"),
                    );
                }
            }
        }
    }

    // Write only when something changed. Writing unconditionally meant that
    // `drft lock <dir>` in a repo that had never been locked created a valid,
    // parseable, zero-entry lockfile — a baseline covering nothing, produced by a
    // command that reported success, which made every staleness rule a no-op while
    // the file's presence made it look established.
    if !locked.is_empty() || !dropped.is_empty() {
        lock::write(graph_root, &existing, &writer)?;
    }
    drop(writer);
    report_lock(format, all, &locked, &dropped, hints, invocation)?;
    Ok(ExitStatus::Success.code())
}

/// Stop a lock when another run wrote an entry it would change while it was
/// reading files, and what this run read of that entry is no longer current
/// (#182). Nothing is written. Writing would replace the other run's claim with
/// an observation that is not current, so its report of success would no
/// longer hold.
fn refuse_superseded(paths: Vec<String>) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let named: Vec<String> = paths.iter().map(|p| drft::util::one_line(p)).collect();
    anyhow::bail!(
        "another `drft lock` changed the entry for {} while this run was reading files, \
         and this run cannot show that what it read is still current, so it wrote \
         nothing. Review the current content, then run this lock again.",
        named.join(", ")
    );
}

/// Report what a lock actually wrote.
///
/// `lock` printed nothing at all until this landed, so a caller could not tell a
/// lock that covered five files from one that covered none without reading
/// `.drft/lock.toml` by hand. The count makes the difference observable; naming
/// the nodes makes a scoped lock's exact coverage visible at the moment it happens
/// rather than at the next `check`.
fn report_lock(
    format: OutputFormat,
    all: bool,
    locked: &[String],
    dropped: &[String],
    hints: &mut Hints,
    invocation: &mut Invocation,
) -> Result<()> {
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Available(locked.len()),
        edges: Availability::Unavailable(UnavailableReason::NotObserved),
        findings: Availability::Unavailable(UnavailableReason::NotObserved),
    });
    match format {
        OutputFormat::Json => print_json_document(
            serde_json::to_value(policy::LockResult { locked, dropped })?,
            hints,
            invocation,
            ProjectionOptions {
                count: locked.len() + dropped.len(),
                unit: "nodes",
                next: "redirect stdout — .drft/lock.toml records the same set",
                max_bytes: None,
                controls: "",
            },
        ),
        OutputFormat::Text => {
            fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
                if n == 1 { one } else { many }
            }
            let mut line = format!(
                "locked {} {}",
                locked.len(),
                plural(locked.len(), "node", "nodes")
            );
            if !dropped.is_empty() {
                line.push_str(&format!(
                    ", dropped {} {}",
                    dropped.len(),
                    plural(dropped.len(), "entry", "entries")
                ));
            }
            // Name the nodes for a scoped lock, count them for `--all`.
            //
            // The names make a scoped lock's exact coverage visible. `--all`
            // resolves nothing, so its listing would copy `.drft/lock.toml` and,
            // on a large graph, thousands of lines of it. `dropped` is always
            // named: it is never long, and an entry leaving the baseline is the
            // half worth reading.
            // One node, one line — a node key can carry whatever a path can, and
            // a raw newline here turns a lock report into a record nothing can read.
            if !all {
                for node in locked {
                    line.push_str(&format!("\n  locked  {}", drft::util::one_line(node)));
                }
            }
            for node in dropped {
                line.push_str(&format!("\n  dropped {}", drft::util::one_line(node)));
            }
            write_stdout_line(&line, UsageOutputMode::Text, invocation)
        }
    }
}

/// Build a "node not found" error, suggesting a key that ends with the given path
/// (the common "right file, wrong prefix" miss). A bare missing path also considers
/// the same key with `.md`, but suggestions never participate in selection. With no
/// suggestion, the error adds what the filesystem settles about the path, if anything.
fn not_found_error<'a>(
    keys: impl Iterator<Item = &'a String>,
    graph_root: &Path,
    path: &str,
    exact: Option<&str>,
) -> NotFound {
    let mut needles = exact.into_iter().map(str::to_owned).collect::<Vec<_>>();
    if Path::new(path).extension().is_none()
        && let Some(exact) = exact
    {
        needles.push(format!("{exact}.md"));
    }
    let raw = drft::util::normalize_relative_path(path);
    if !needles.contains(&raw) {
        needles.push(raw.clone());
    }
    if Path::new(path).extension().is_none() {
        needles.push(format!("{raw}.md"));
    }
    let mut matches: Vec<&String> = keys
        .filter(|k| {
            needles
                .iter()
                .any(|needle| k.as_str() == needle || k.ends_with(&format!("/{needle}")))
        })
        .collect();
    matches.sort();
    matches.dedup();
    let message = match matches.as_slice() {
        [] => match Absence::of(graph_root, path, exact) {
            Some(absence) => format!(
                "node not found: \"{}\" — {}",
                drft::util::one_line(path),
                absence.describe()
            ),
            None => format!("node not found: \"{}\"", drft::util::one_line(path)),
        },
        [hit] => format!(
            "node not found: \"{}\" — did you mean \"{}\"?",
            drft::util::one_line(path),
            drft::util::one_line(hit)
        ),
        many => {
            let shown = many
                .iter()
                .take(5)
                .map(|k| format!("\"{}\"", drft::util::one_line(k)))
                .collect::<Vec<_>>();
            let more = if many.len() > shown.len() {
                format!(", and {} more", many.len() - shown.len())
            } else {
                String::new()
            };
            format!(
                "node not found: \"{}\" — multiple matches: {}{more}",
                drft::util::one_line(path),
                shown.join(", ")
            )
        }
    };
    NotFound {
        node: exact.unwrap_or(path).to_owned(),
        message,
    }
}

/// What a miss can say for certain about its path, read from the filesystem
/// only after the miss. Without it, a missing path, one drft leaves out, and a
/// mistyped pattern read alike, and a caller lists the directory to tell them
/// apart. Where the filesystem does not settle a claim, `of` returns `None` and
/// the miss says what it always said. Why a present path is left out (an ignore,
/// a pruned directory, a symlink, a special file) is not among the claims.
enum Absence {
    /// The operand, rejected by `graph_key`, resolves through any symlinks to a
    /// place outside the graph root.
    Outside,
    /// No entry has this name in a readable listing, and the filesystem finds
    /// nothing at this spelling either.
    Missing,
    /// An entry with exactly this spelling exists on the path the walk reads, and
    /// no node is there.
    NotInGraph,
}

impl Absence {
    fn of(graph_root: &Path, arg: &str, key: Option<&str>) -> Option<Self> {
        let Some(key) = key else {
            // `graph_key` gives up lexically on the root itself, on a `..` that
            // climbs out and back in, and on an absolute path spelled off the
            // root. Only where the path really is decides "outside". A `..` past
            // the nearest existing ancestor climbs from a place that does not
            // exist, so it settles nothing. A symlink as that ancestor is in two
            // places, its entry and its target, and is outside only when both are.
            let root = std::fs::canonicalize(graph_root).ok()?;
            let path = graph_root.join(arg);
            let nearest = path
                .ancestors()
                .find(|p| std::fs::symlink_metadata(p).is_ok())?;
            let climbs = path
                .strip_prefix(nearest)
                .ok()?
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
            if climbs {
                return None;
            }
            if std::fs::symlink_metadata(nearest).ok()?.is_symlink() {
                let entry = std::fs::canonicalize(nearest.parent()?)
                    .ok()?
                    .join(nearest.file_name()?);
                if entry.starts_with(&root) {
                    return None;
                }
            }
            let real = std::fs::canonicalize(nearest).ok()?;
            return (!real.starts_with(&root)).then_some(Self::Outside);
        };
        // The key spells the operand only when normalization changed nothing that
        // matters: `..` is collapsed lexically though a symlink may redirect it,
        // and a backslash becomes a separator off Windows.
        let lexical = Path::new(arg)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
            || (cfg!(not(windows)) && arg.contains('\\'));
        if lexical {
            return None;
        }
        // Walk the key one component at a time, comparing exact names: a
        // case-insensitive or normalizing filesystem would otherwise report a
        // differently spelled path as present, or as absent.
        let mut path = graph_root.to_path_buf();
        for part in key.split('/') {
            let spelled = std::fs::read_dir(&path)
                .ok()?
                .filter_map(|entry| entry.ok())
                .any(|entry| entry.file_name() == std::ffi::OsStr::new(part));
            if !spelled {
                return match std::fs::symlink_metadata(path.join(part)) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Self::Missing),
                    _ => None,
                };
            }
            path.push(part);
        }
        // A trailing slash claims a directory; on anything else the operand names
        // nothing, and "exists" would be false.
        if arg.ends_with('/') && !path.is_dir() {
            return None;
        }
        Some(Self::NotInGraph)
    }

    fn describe(&self) -> &'static str {
        match self {
            Self::Outside => "it resolves outside the graph root",
            Self::Missing => "no such path under the graph root",
            Self::NotInGraph => "the path exists, but it is not in the graph",
        }
    }
}

/// The leading directory of a glob, before its first component carrying a glob
/// metacharacter: `notes` for `notes/*.md`, none for `*.md`.
fn literal_dir(pattern: &str) -> Option<&str> {
    let len: usize = pattern
        .split('/')
        .take_while(|component| !has_glob_meta(component))
        .map(|component| component.len() + 1)
        .sum();
    (len > 0).then(|| &pattern[..len - 1])
}

/// The zero-match hint for a glob. When nothing in the graph sits below the
/// glob's leading directory and the filesystem says why, the hint says that;
/// otherwise it keeps the advice to check the pattern.
fn zero_match_hint(composed: &drft::model::Graph, graph_root: &Path, selector: &str) -> Hint {
    let pattern_advice = || {
        Hint::new("zero-match-selector", "matched no nodes")
            .at(selector)
            .with_next(
                "check the pattern against node keys — `*` stops at a path \
                 separator, `**` crosses it",
            )
    };
    let Some(dir) = literal_dir(selector) else {
        return pattern_advice();
    };
    let key = graph_key(graph_root, dir);
    // Nodes below the directory mean the path is fine and the pattern missed.
    // The directory's own node does not count: it can stay in the graph when an
    // ignore removes everything under it.
    if let Some(key) = key.as_deref() {
        let below = format!("{key}/");
        if composed.nodes.keys().any(|k| k.starts_with(&below)) {
            return pattern_advice();
        }
    }
    let shown = drft::util::one_line(dir.trim_end_matches('/'));
    let said = |message: String| Hint::new("zero-match-selector", message).at(selector);
    match Absence::of(graph_root, dir, key.as_deref()) {
        Some(Absence::Outside) => said(format!(
            "matched no nodes; `{shown}/` is outside the graph root"
        )),
        Some(Absence::Missing) => said(format!(
            "matched no nodes; `{shown}/` does not exist under the graph root"
        )),
        Some(Absence::NotInGraph)
            if graph_root.join(key.as_deref().unwrap_or_default()).is_dir() =>
        {
            said(format!(
                "matched no nodes; `{shown}/` exists, but nothing under it is in the graph"
            ))
        }
        // A leading component that is not a directory, or a path the filesystem
        // does not settle: the pattern is still the thing to check.
        Some(Absence::NotInGraph) | None => pattern_advice(),
    }
}

/// Resolve `impact`'s seeds. A seed is a node, or a path that current edges still
/// target, such as a deleted file whose dependents are what the caller needs.
///
/// An argument is held to the exact-path contract: anything else exits 2 with a
/// suggestion, so a typo never reads as a file with no dependents, and every such
/// argument is named in the one error. `-` reads
/// paths from stdin instead, newline-separated or NUL-separated, resolved against
/// the start directory as arguments are. Those lists come from other tools, such
/// as a VCS diff, and routinely name paths outside the graph, so an unmatched one
/// is skipped and reported in a hint rather than failing the run.
fn impact_seeds(
    composed: &drft::model::Graph,
    graph_root: &Path,
    paths: &[String],
    hints: &mut Hints,
) -> Result<Vec<String>> {
    let targets: std::collections::HashSet<&str> =
        composed.edges.iter().map(|e| e.target.as_str()).collect();
    let seed_key = |path: &str| {
        graph_key(graph_root, path)
            .filter(|key| composed.nodes.contains_key(key) || targets.contains(key.as_str()))
    };
    // Every argument is checked before stdin is read, so a mistyped argument
    // fails at once rather than after the list on stdin closes.
    let misses = paths
        .iter()
        .filter(|path| *path != "-" && seed_key(path).is_none())
        .map(|path| {
            not_found_error(
                composed.nodes.keys(),
                graph_root,
                path,
                graph_key(graph_root, path).as_deref(),
            )
            .into()
        })
        .collect();
    if let Some(error) = operand_error(misses) {
        return Err(error);
    }
    let mut seeds: Vec<String> = Vec::new();
    let mut read_stdin = false;
    for path in paths {
        if path != "-" {
            if let Some(key) = seed_key(path)
                && !seeds.contains(&key)
            {
                seeds.push(key);
            }
            continue;
        }
        if read_stdin {
            continue;
        }
        read_stdin = true;
        let mut input = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut input)
            .context("failed to read paths from stdin")?;
        // A filename cannot hold NUL, so NUL-separated input is unambiguous and
        // taken verbatim. Line-separated input drops a CR before each newline.
        let nul = input.contains(&0);
        let listed: Vec<String> = input
            .split(|byte| *byte == if nul { b'\0' } else { b'\n' })
            .map(|entry| {
                if nul {
                    entry
                } else {
                    entry.strip_suffix(b"\r").unwrap_or(entry)
                }
            })
            .filter(|entry| !entry.is_empty())
            .map(|entry| String::from_utf8_lossy(entry).into_owned())
            .collect();
        if listed.is_empty() {
            hints.push(
                Hint::new(
                    "no-stdin-paths",
                    "stdin supplied no paths, so it contributed no seeds",
                )
                .with_next(
                    "check the command producing the list; its failure reads the same as an empty change",
                ),
            );
        }
        // One hint per skipped path, with the path as its locus, so a reader can
        // act on each without parsing a joined list. The advice is shared, so
        // only the first carries it.
        let mut advised = false;
        for entry in listed {
            match seed_key(&entry) {
                Some(key) if !seeds.contains(&key) => seeds.push(key),
                Some(_) => {}
                None => {
                    let mut hint = Hint::new(
                        "unmatched-stdin-path",
                        "read from stdin, but not in the graph and no file links it; skipped",
                    )
                    .at(entry);
                    if !advised {
                        advised = true;
                        hint = hint.with_next("stdin paths resolve against the start directory, as arguments do; when the graph root is below a repository root, list them relative to it (for Git, `git diff --no-renames --name-only --relative -z <rev>`)");
                    }
                    hints.push(hint);
                }
            }
        }
    }
    Ok(seeds)
}

/// Count the regular files in the graph that no configured graph's `files`
/// globs match, whose links no traversal can follow, and say which links a
/// result may be missing for that reason, so a short or empty list is not read
/// as complete. Walking inbound or both ways from at least one seed, any such
/// file may link a seed, parsed or not, so an `unparsed-files` hint names them.
/// The hint leaves out a seed when no other seed resolved for it to link, since
/// impact never lists a seed as its own neighbour, though the count keeps it;
/// with none to name, the hint stays quiet. Walking outbound or both ways, an
/// unparsed seed in the graph has links of its own that cannot appear, so an
/// `unparsed-seed` hint names it. A directory or a symlink is never a file a
/// graph would read.
fn hint_unparsed(
    composed: &drft::model::Graph,
    config: &Config,
    seeds: &[String],
    direction: impact::Direction,
    hints: &mut Hints,
) -> Result<usize> {
    let globs = config
        .graphs
        .values()
        .map(|graph| config::compile_globs(&graph.files))
        .collect::<Result<Vec<_>>>()?;
    let parsed = |path: &str| {
        globs
            .iter()
            .any(|files| files.as_ref().is_none_or(|set| set.is_match(path)))
    };
    let is_unparsed_file = |path: &str| {
        composed
            .nodes
            .get(path)
            .is_some_and(|node| node.fs_type() == Some("file"))
            && !parsed(path)
    };
    let unparsed: Vec<&str> = composed
        .nodes
        .keys()
        .map(String::as_str)
        .filter(|path| is_unparsed_file(path))
        .collect();
    const NEXT: &str = "drft sees links only in files a graph's `files` globs match";
    let unseen: Vec<&str> = unparsed
        .iter()
        .copied()
        .filter(|path| seeds.len() > 1 || seeds.first().is_none_or(|seed| seed != path))
        .collect();
    if direction != impact::Direction::Outbound && !seeds.is_empty() && !unseen.is_empty() {
        // Name the first few, so a small set needs no second command to find; a
        // large one is searched as a tree anyway.
        const NAMED: usize = 5;
        let count = unseen.len();
        let mut names = unseen[..count.min(NAMED)].join(", ");
        if count > NAMED {
            write!(names, ", and {} more", count - NAMED)?;
        }
        let (files, them) = if count == 1 {
            ("file", "it")
        } else {
            ("files", "them")
        };
        hints.push(
            Hint::new(
                "unparsed-files",
                format!(
                    "no configured graph's `files` globs match {count} {files} ({names}), so links written in {them} cannot appear in this result"
                ),
            )
            .with_next(format!(
                "search those files directly, for example with grep, for references to the seeds or to the files listed, and read any listed one for its own references; {NEXT}"
            )),
        );
    }
    if direction != impact::Direction::Inbound {
        // One hint per seed, so each carries its path as the locus.
        for seed in seeds.iter().filter(|seed| is_unparsed_file(seed)) {
            hints.push(
                Hint::new(
                    "unparsed-seed",
                    "no configured graph parses this file, so links written in it cannot appear in this result",
                )
                .at(seed.as_str())
                .with_next(format!(
                    "read this file for its references directly; {NEXT}"
                )),
            );
        }
    }
    Ok(unparsed.len())
}

/// Resolve a lock path to a node key present in the graph or, when its file is
/// gone, in the existing lockfile. A live node re-snapshots; a key that survives
/// only in the lock is a deletion under review, and naming it drops the entry.
/// This is what lets a `removed-node` finding be cleared by locking the vanished
/// path — the reviewed-deletion case the graph alone cannot resolve. Suggestions
/// on a miss search both the graph and the lockfile, so a mistyped deleted path
/// still gets one.
fn resolve_lock_node(
    composed: &drft::model::Graph,
    existing: &lock::Lock,
    graph_root: &Path,
    path: &str,
    _hints: &mut Hints,
) -> Result<String> {
    let exact = graph_key(graph_root, path);
    if let Some(key) = &exact
        && (composed.nodes.contains_key(key) || existing.nodes.contains_key(key))
    {
        return Ok(key.clone());
    }
    Err(not_found_error(
        composed.nodes.keys().chain(existing.nodes.keys()),
        graph_root,
        path,
        exact.as_deref(),
    )
    .into())
}

/// Resolve `arg` (relative to the start directory, which is the graph root, or
/// absolute) to a graph-root-relative node key. Normalization is lexical —
/// `.`/`..` are resolved without touching the filesystem, so symlink node
/// identities are preserved. Returns `None` when the path resolves outside
/// `graph_root`.
fn graph_key(graph_root: &Path, arg: &str) -> Option<String> {
    // Windows paths use `\` as their separator, and `canonicalize` yields
    // verbatim roots there, so normalize the user-facing spelling before
    // resolving `.`/`..` components or comparing with the root.
    let candidate = if cfg!(windows) {
        std::path::PathBuf::from(arg.replace('/', "\\"))
    } else {
        std::path::PathBuf::from(arg)
    };

    // Resolve a relative operand by its own components, without joining it to
    // the root: on Windows `canonicalize` gives `graph_root` a verbatim prefix
    // that lexical normalization would then have to carry.
    if !candidate.is_absolute() {
        let mut parts = Vec::new();
        for component in candidate.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    parts.pop()?;
                }
                std::path::Component::Normal(part) => parts.push(part.to_os_string()),
                std::path::Component::Prefix(_) | std::path::Component::RootDir => return None,
            }
        }
        let key = parts
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
            .replace('\\', "/");
        return (!key.is_empty()).then_some(key);
    }

    #[cfg(windows)]
    {
        windows_absolute_graph_key(&candidate, graph_root)
    }
    #[cfg(not(windows))]
    {
        let abs = drft::util::normalize_relative_path(&candidate.to_string_lossy());
        let graph_root = drft::util::normalize_relative_path(&graph_root.to_string_lossy());
        let rel = Path::new(&abs).strip_prefix(&graph_root).ok()?;
        let key = rel.to_string_lossy().replace('\\', "/");
        (!key.is_empty()).then_some(key)
    }
}

#[cfg(windows)]
#[derive(PartialEq)]
enum WindowsPrefix {
    Disk(u8),
    Unc(String, String),
    Verbatim(String),
    Device(String),
}

/// Compare ordinary and verbatim spellings of one absolute Windows path
/// without canonicalizing the operand. The operand may name a deleted lock
/// entry, so resolution must remain lexical and must not require it to exist.
#[cfg(windows)]
fn windows_absolute_graph_key(candidate: &Path, graph_root: &Path) -> Option<String> {
    fn folded(part: &OsStr) -> String {
        part.to_string_lossy().to_ascii_lowercase()
    }

    fn split(path: &Path) -> Option<(WindowsPrefix, Vec<OsString>)> {
        use std::path::{Component, Prefix};

        let mut components = path.components();
        let prefix = match components.next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    WindowsPrefix::Disk(drive.to_ascii_uppercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    WindowsPrefix::Unc(folded(server), folded(share))
                }
                Prefix::Verbatim(value) => WindowsPrefix::Verbatim(folded(value)),
                Prefix::DeviceNS(value) => WindowsPrefix::Device(folded(value)),
            },
            _ => return None,
        };
        if !matches!(components.next(), Some(Component::RootDir)) {
            return None;
        }

        let mut parts = Vec::new();
        for component in components {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    parts.pop()?;
                }
                Component::Normal(part) => parts.push(part.to_os_string()),
                Component::Prefix(_) | Component::RootDir => return None,
            }
        }
        Some((prefix, parts))
    }

    let (root_prefix, root_parts) = split(graph_root)?;
    let compare = |path: &Path| {
        let (candidate_prefix, candidate_parts) = split(path)?;
        if candidate_prefix != root_prefix || !candidate_parts.starts_with(&root_parts) {
            return None;
        }
        let key = candidate_parts[root_parts.len()..]
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        (!key.is_empty()).then_some(key)
    };

    if let Some(key) = compare(candidate) {
        return Some(key);
    }

    // Canonicalizing `-C` can expand an 8.3 ancestor name even after equivalent
    // disk prefixes have been normalized. Resolve the nearest existing ancestor
    // to the same spelling, but never canonicalize the leaf: it may be a symlink
    // node or a removed lock entry. If directories were removed too, retain them
    // as a lexical suffix beneath the first ancestor that still exists.
    let mut ancestor = candidate.parent()?.to_path_buf();
    let mut suffix = vec![candidate.file_name()?.to_os_string()];
    loop {
        match std::fs::canonicalize(&ancestor) {
            Ok(mut resolved) => {
                for part in suffix.iter().rev() {
                    resolved.push(part);
                }
                return compare(&resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                suffix.push(ancestor.file_name()?.to_os_string());
                ancestor = ancestor.parent()?.to_path_buf();
            }
            Err(_) => return None,
        }
    }
}

fn run_graph(
    context: &mut RunContext<'_>,
    raw: bool,
    format: OutputFormat,
    max_bytes: Option<usize>,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;

    // `--raw` dumps the per-graph fragment set — a JSON structure with no text
    // projection — so it is JSON-only and ignores `--format`. The composed views
    // below honor it.
    if raw {
        // Distinct paths, not a per-fragment sum: the same file appears in every
        // graph that matched it, and counting it twice would make the same hint
        // name mean something different here than everywhere else.
        let count = set
            .graphs
            .iter()
            .flat_map(|g| g.nodes.keys())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        invocation.observe_result_sizes(ResultSizes {
            nodes: Availability::Available(count),
            edges: Availability::Unavailable(UnavailableReason::NotObserved),
            findings: Availability::Unavailable(UnavailableReason::NotObserved),
        });
        let rendered = serde_json::to_string_pretty(&set)?;
        if let Some(hint) =
            large_projection_hint(count, "nodes", rendered.len(), NARROW_WITH_READ_VERB)
        {
            hints.push(hint);
        }
        let rendered = format!("{rendered}\n");
        enforce_output_budget(
            &rendered,
            max_bytes,
            "read a scoped result with `drft nodes <selector>` or `drft edges <selector>`",
            OutputMode::RawGraphSet.is_json(format),
            invocation,
        )?;
        write_stdout(&rendered, UsageOutputMode::RawGraphSet, invocation)?;
        return Ok(ExitStatus::Success.code());
    }

    let composed = compose::compose(&set);
    let node_count = composed.nodes.len();
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Available(composed.nodes.len()),
        edges: Availability::Available(composed.edges.len()),
        findings: Availability::Unavailable(UnavailableReason::NotObserved),
    });
    match format {
        OutputFormat::Json => {
            let rendered = serde_json::to_string_pretty(&composed.into_document())?;
            if let Some(hint) =
                large_projection_hint(node_count, "nodes", rendered.len(), NARROW_WITH_READ_VERB)
            {
                hints.push(hint);
            }
            let rendered = format!("{rendered}\n");
            enforce_output_budget(
                &rendered,
                max_bytes,
                "read a scoped result with `drft nodes <selector>` or `drft edges <selector>`",
                true,
                invocation,
            )?;
            write_stdout(&rendered, UsageOutputMode::BareJgf, invocation)?;
        }
        OutputFormat::Text => {
            // The whole composed graph as text: every node's metadata, then every
            // edge. `# nodes` / `# edges` headers keep the two sections legible
            // for a model reading the graph without parsing JSON. Reuses the same
            // per-node/per-edge rendering as `drft nodes` and `drft edges`.
            let keys = resolve_selectors(&composed, graph_root, &[], hints)?;
            let node_text = nodes::format_text(&nodes::project(&composed, &keys, &[], &[]));
            let edge_text = edges::format_text(&edges::project(&composed, None, &[], &[]));
            let text = projection::join_sections(&[("nodes", &node_text), ("edges", &edge_text)]);
            print_text_projection(
                &text,
                hints,
                invocation,
                ProjectionOptions {
                    count: node_count,
                    unit: "nodes",
                    next: NARROW_WITH_READ_VERB,
                    max_bytes,
                    controls: "read a scoped result with `drft nodes <selector>` or `drft edges <selector>`",
                },
            )?;
        }
    }
    Ok(ExitStatus::Success.code())
}

/// Project the composed graph's nodes and their metadata, scoped by `selectors`
/// and narrowed by `namespaces`/`fields`. A reader: expanding a selector to many
/// nodes is expected and has no side effect.
fn run_nodes(
    context: &mut RunContext<'_>,
    format: OutputFormat,
    selectors: &[String],
    namespaces: &[String],
    fields: &[String],
    max_bytes: Option<usize>,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;
    let composed = compose::compose(&set);
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());

    // Validate namespaces up front: a typo must error, not read as an empty
    // answer. Normalize to the `@<graph>` keys the projection matches on.
    let requested_ns = resolve_namespaces(config, namespaces)?;

    let keys = resolve_selectors(&composed, graph_root, selectors, hints)?;
    let projected = nodes::project(&composed, &keys, &requested_ns, fields);
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Available(projected.len()),
        edges: Availability::Unavailable(UnavailableReason::NotObserved),
        findings: Availability::Unavailable(UnavailableReason::NotObserved),
    });

    match format {
        OutputFormat::Json => {
            let output = serde_json::to_value(policy::NodesResult {
                total: projected.len(),
                nodes: &projected,
            })?;
            print_json_document(
                output,
                hints,
                invocation,
                ProjectionOptions {
                    count: projected.len(),
                    unit: "nodes",
                    next: NARROW_WITH_SELECTOR,
                    max_bytes,
                    controls: "narrow it with selectors, --namespace, or --field",
                },
            )?;
        }
        OutputFormat::Text => {
            // One compact block per node — id, indented namespaces, fields — so a
            // model can read it for grounding without parsing JSON.
            print_text_projection(
                &nodes::format_text(&projected),
                hints,
                invocation,
                ProjectionOptions {
                    count: projected.len(),
                    unit: "nodes",
                    next: NARROW_WITH_SELECTOR,
                    max_bytes,
                    controls: "narrow it with selectors, --namespace, or --field",
                },
            )?;
        }
    }

    Ok(ExitStatus::Success.code())
}

/// Project the composed graph's edges, matched on source: the selector picks source
/// nodes, and every edge leaving them is returned — the outbound one-hop view. A
/// reader, so expanding a selector to many sources is expected and has no side
/// effect. With no selector, every edge is projected.
fn run_edges(
    context: &mut RunContext<'_>,
    format: OutputFormat,
    selectors: &[String],
    namespaces: &[String],
    fields: &[String],
    max_bytes: Option<usize>,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;
    let composed = compose::compose(&set);
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());

    let requested_ns = resolve_namespaces(config, namespaces)?;
    // Edges match on source, so a selector resolves to the source node set. No
    // selector means every edge — passed as `None` so it never rides on the node
    // set, keeping the "every edge" guarantee independent of that coupling.
    let sources = if selectors.is_empty() {
        None
    } else {
        Some(resolve_selectors(&composed, graph_root, selectors, hints)?)
    };
    let projected = edges::project(&composed, sources.as_deref(), &requested_ns, fields);
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Unavailable(UnavailableReason::NotObserved),
        edges: Availability::Available(projected.len()),
        findings: Availability::Unavailable(UnavailableReason::NotObserved),
    });

    match format {
        OutputFormat::Json => {
            let output = serde_json::to_value(policy::EdgesResult {
                total: projected.len(),
                edges: &projected,
            })?;
            print_json_document(
                output,
                hints,
                invocation,
                ProjectionOptions {
                    count: projected.len(),
                    unit: "edges",
                    next: NARROW_WITH_SELECTOR,
                    max_bytes,
                    controls: "narrow it with selectors, --namespace, or --field",
                },
            )?;
        }
        OutputFormat::Text => {
            // One compact block per edge — `source → target`, then its metadata.
            print_text_projection(
                &edges::format_text(&projected),
                hints,
                invocation,
                ProjectionOptions {
                    count: projected.len(),
                    unit: "edges",
                    next: NARROW_WITH_SELECTOR,
                    max_bytes,
                    controls: "narrow it with selectors, --namespace, or --field",
                },
            )?;
        }
    }

    Ok(ExitStatus::Success.code())
}

/// Validate each requested namespace against the declared graphs (`fs` plus every
/// `[graphs.*]`) and normalize it to its `@<graph>` metadata key, deduped in the
/// order given. An unknown namespace is a typo — error, listing the declared
/// graphs — so it never reads as an empty answer.
fn resolve_namespaces(config: &Config, namespaces: &[String]) -> Result<Vec<String>> {
    // `fs` plus every configured graph, sorted for a deterministic error listing.
    let declared: std::collections::BTreeSet<&str> = config
        .graphs
        .keys()
        .map(String::as_str)
        .chain(std::iter::once("fs"))
        .collect();

    let mut normalized: Vec<String> = Vec::new();
    for name in namespaces {
        let bare = name.strip_prefix('@').unwrap_or(name);
        if !declared.contains(bare) {
            anyhow::bail!(
                "unknown namespace \"{name}\" — declared graphs: {}",
                declared.iter().copied().collect::<Vec<_>>().join(", ")
            );
        }
        let key = nodes::normalize_namespace(name);
        if !normalized.contains(&key) {
            normalized.push(key);
        }
    }
    Ok(normalized)
}

/// Resolve the positional selectors to node keys, sorted and deduped. With none,
/// the whole node set. Each selector is a globset pattern over node keys, a bare
/// directory (its recursive subtree), or an exact path.
fn resolve_selectors(
    composed: &drft::model::Graph,
    graph_root: &Path,
    selectors: &[String],
    hints: &mut Hints,
) -> Result<Vec<String>> {
    if selectors.is_empty() {
        return Ok(composed.nodes.keys().cloned().collect());
    }

    // Selectors dedupe, so their hints and misses do too — a repeated selector is
    // one mistake, and saying it twice reads as two.
    let mut seen = std::collections::BTreeSet::new();
    let keys: std::collections::BTreeSet<String> = resolve_each(
        selectors
            .iter()
            .filter(|selector| seen.insert(*selector))
            .map(|selector| resolve_selector(composed, graph_root, selector, hints)),
    )?
    .into_iter()
    .flatten()
    .collect();
    Ok(keys.into_iter().collect())
}

/// Resolve one selector to matching node keys.
///
/// A glob selector matches its pattern against node keys, graph-root-relative like
/// `.drft/config.toml`'s `files`/`ignore`; an empty match is a legitimate query result. A
/// selector with no glob metacharacters is resolved against the start directory: an exact file
/// resolves to itself, and a bare directory expands to its recursive subtree
/// (`docs/` ⇒ `docs/**`) — the same set the glob spelling names, so there is no
/// wrong spelling. An explicit path that matches nothing is a likely typo and
/// errors with a suggestion, rather than reading as empty.
fn resolve_selector(
    composed: &drft::model::Graph,
    graph_root: &Path,
    selector: &str,
    hints: &mut Hints,
) -> Result<Vec<String>> {
    if has_glob_meta(selector) {
        let matched = glob_match_keys(composed, selector)?;
        // A pattern that matches nothing is a legitimate query result, so it stays
        // an empty answer rather than an error — but an empty answer reads exactly
        // like a clean one, which is what the hint is for.
        if matched.is_empty() {
            hints.push(zero_match_hint(composed, graph_root, selector));
        }
        return Ok(matched);
    }

    let mut matched: Vec<String> = Vec::new();
    let prefix = graph_key(graph_root, selector);

    // Does the exact key name a directory node? A trailing slash also declares a
    // directory outright. Either way, a directory is represented by the subtree
    // below, not the bare directory node — so `docs`, `docs/`, and `docs/**` name
    // one set, while a sibling `docs.md` remains separate.
    let names_dir = prefix
        .as_deref()
        .and_then(|key| composed.nodes.get(key))
        .is_some_and(|node| node.fs_type() == Some("directory"));
    let is_dir = names_dir || selector.ends_with('/');

    // A non-directory selector resolves only to the exact node it names.
    if !is_dir
        && let Some(key) = &prefix
        && composed.nodes.contains_key(key)
    {
        matched.push(key.clone());
    }

    // Directory ⇒ recursive subtree (`docs/` ⇒ `docs/**`). `graph_key` normalizes
    // the selector to a graph-root-relative prefix the same way exact resolution does.
    if let Some(prefix) = &prefix {
        for key in glob_match_keys(composed, &format!("{prefix}/**"))? {
            if !matched.contains(&key) {
                matched.push(key);
            }
        }
    }

    // Nothing resolved is a likely typo — error with a suggestion — unless the
    // selector named a real directory that simply has no descendants, which is a
    // legitimate empty result.
    if matched.is_empty() && !names_dir {
        return Err(not_found_error(
            composed.nodes.keys(),
            graph_root,
            selector,
            prefix.as_deref(),
        )
        .into());
    }
    // A real directory with nothing below it in the graph: a true empty result,
    // and the one case above that does not error. Say so rather than let it pass
    // for a clean projection of nothing.
    if matched.is_empty() {
        hints.push(
            Hint::new(
                "zero-match-selector",
                "is a directory with no files in the graph",
            )
            .at(selector),
        );
    }
    Ok(matched)
}

/// Whether a selector carries glob metacharacters — the signal that switches it
/// from an exact/subtree path to a pattern matched against node keys.
fn has_glob_meta(selector: &str) -> bool {
    selector.contains(['*', '?', '[', ']', '{', '}'])
}

/// Match one glob pattern against the composed graph's node keys, graph-root-
/// relative like `.drft/config.toml`'s `files`/`ignore`. Node keys iterate sorted, so the
/// result is sorted; an empty match is a legitimate reader result.
fn glob_match_keys(composed: &drft::model::Graph, pattern: &str) -> Result<Vec<String>> {
    let set = drft::config::compile_globs(std::slice::from_ref(&pattern.to_string()))?
        .expect("a single non-empty pattern compiles to a set");
    Ok(composed
        .nodes
        .keys()
        .filter(|k| set.is_match(k.as_str()))
        .cloned()
        .collect())
}

/// List the nodes reached from `paths` in `direction` (a structural query;
/// `paths` is required by the CLI).
fn run_impact(
    context: &mut RunContext<'_>,
    format: OutputFormat,
    paths: &[String],
    depth: Depth,
    direction: Direction,
    max_bytes: Option<usize>,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;
    let composed = compose::compose(&set);
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());

    let seeds = impact_seeds(&composed, graph_root, paths, hints)?;

    let dir = match direction {
        Direction::Inbound => impact::Direction::Inbound,
        Direction::Outbound => impact::Direction::Outbound,
        Direction::Both => impact::Direction::Both,
    };
    let unparsed = hint_unparsed(&composed, config, &seeds, dir, hints)?;
    let impacted = impact::compute(&composed, &seeds, dir, depth.max_hops());
    let beyond_depth = impact::beyond_depth(&composed, &seeds, dir, depth.max_hops());

    let has_construction_findings =
        !rules::check::apply_policy(build_findings.clone(), config).is_empty();
    let lock = if context.keeps_baseline {
        lock::read(graph_root, hints)?
    } else {
        None
    };
    let diagnostics = impact::diagnostics(
        &composed,
        &seeds,
        dir,
        depth.max_hops(),
        &impacted,
        lock.as_ref(),
        config,
        build_findings,
    );
    invocation.observe_findings(FindingCoverage::SelectedImpactDiagnostics, &diagnostics);
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Available(impacted.len()),
        edges: Availability::Unavailable(UnavailableReason::NotObserved),
        findings: Availability::Available(diagnostics.len()),
    });
    let unit = if diagnostics.is_empty() {
        "nodes"
    } else {
        "nodes plus diagnostics"
    };
    let controls = if has_construction_findings {
        "increase --max-bytes or repair the read failures; narrow the seeds, --depth, or --direction for traversal output only, since construction diagnostics cover all configured graphs"
    } else {
        "increase --max-bytes or narrow the seeds, --depth, or --direction"
    };

    match format {
        OutputFormat::Json => {
            let output = serde_json::to_value(policy::ImpactResult {
                seeds: &seeds,
                total: impacted.len(),
                beyond_depth,
                unparsed,
                impacted: &impacted,
                diagnostics: &diagnostics,
            })?;
            print_json_document(
                output,
                hints,
                invocation,
                ProjectionOptions {
                    count: impacted.len(),
                    unit,
                    next: controls,
                    max_bytes,
                    controls,
                },
            )?;
        }
        OutputFormat::Text => {
            let mut text = String::new();
            if impacted.is_empty() {
                let empty = match direction {
                    Direction::Inbound => "no dependents found",
                    Direction::Outbound => "no dependencies found",
                    Direction::Both => "no connected nodes found",
                };
                let qualifier = if diagnostics.is_empty() {
                    ""
                } else {
                    " in the current graph"
                };
                writeln!(text, "{empty}{qualifier}")?;
            } else {
                // One edge per line, in review order, always oriented the way
                // its links run, `doc.md:3 → src.md`, as `edges` orients it:
                // the file holding the link comes first, with its lines, in
                // every direction. The suffix gives the impacted node's depth. A
                // seed's edges all join it to another seed, so its rows say
                // both ends were passed in. Walking both ways, a link between
                // two seeds belongs to both entries and is printed once. Rows
                // come in review-priority order; the metrics behind it are not
                // reported. Fragments the links carry follow in brackets; a
                // spelling that differs only by relative path is left to JSON,
                // since nearly every link from a subdirectory would carry one.
                let mut printed: std::collections::HashSet<(&str, &str)> =
                    std::collections::HashSet::new();
                for i in &impacted {
                    let seed = if i.seed { ", both passed in" } else { "" };
                    for edge in &i.edges {
                        if !printed.insert((&edge.source, &edge.target)) {
                            continue;
                        }
                        let source = format!(
                            "{}{}",
                            drft::util::one_line(&edge.source),
                            impact::lines_suffix(&edge.lines())
                        );
                        let target = drft::util::one_line(&edge.target);
                        let mut fragments: Vec<&str> = Vec::new();
                        for fragment in edge.links.iter().filter_map(|l| l.fragment.as_deref()) {
                            if !fragments.contains(&fragment) {
                                fragments.push(fragment);
                            }
                        }
                        let written = if fragments.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", drft::util::one_line(&fragments.join(", ")))
                        };
                        writeln!(
                            text,
                            "{source} → {target}{written} (depth {}{seed})",
                            i.depth
                        )?;
                    }
                }
                // Said only when there is something past the bound, so a list
                // with nothing beyond it reads as complete because it is.
                if let Some(max) = depth.max_hops().filter(|_| beyond_depth > 0) {
                    let nodes = if beyond_depth == 1 { "node" } else { "nodes" };
                    writeln!(
                        text,
                        "{beyond_depth} more {nodes} beyond --depth {max}; widen with --depth all"
                    )?;
                }
            }
            if has_construction_findings {
                writeln!(
                    text,
                    "graph read has diagnostics; dependency coverage may be incomplete"
                )?;
            }
            for finding in &diagnostics {
                writeln!(text, "{}", finding.format_text())?;
            }
            print_text_projection(
                &text,
                hints,
                invocation,
                ProjectionOptions {
                    count: impacted.len(),
                    unit,
                    next: controls,
                    max_bytes,
                    controls,
                },
            )?;
        }
    }

    Ok(ExitStatus::Success.code())
}

/// Check the composed graph against the lockfile, reporting drift and structural
/// findings. Errors exit 1, warnings exit 0.
fn run_check(
    context: &mut RunContext<'_>,
    format: OutputFormat,
    color: ColorChoice,
) -> Result<i32> {
    let graph_root = context.graph_root;
    let config = context.config;
    let hints = &mut *context.hints;
    let invocation = &mut *context.invocation;
    let mut build_findings = Vec::new();
    let set = graphs::build_set(graph_root, config, hints, &mut build_findings);
    invocation.observe_findings(FindingCoverage::ConstructionDiagnostics, &build_findings);
    let set = set?;
    let composed = compose::compose(&set);
    invocation.observe_graph_sizes(set.graphs.len(), composed.nodes.len(), composed.edges.len());
    let lock = if context.keeps_baseline {
        lock::read(graph_root, hints)?
    } else {
        None
    };
    let baseline = if context.keeps_baseline {
        rules::check::Baseline::Kept(lock.as_ref())
    } else {
        rules::check::Baseline::NotKept
    };

    let findings = rules::check::run(&composed, baseline, config, build_findings);
    invocation.observe_findings(FindingCoverage::FullPolicyFilteredEvaluation, &findings);
    invocation.observe_result_sizes(ResultSizes {
        nodes: Availability::Unavailable(UnavailableReason::NotObserved),
        edges: Availability::Unavailable(UnavailableReason::NotObserved),
        findings: Availability::Available(findings.len()),
    });

    let colorize = use_color(color, format);
    match format {
        OutputFormat::Text => {
            let mut output = String::new();
            for f in &findings {
                if colorize {
                    writeln!(output, "{}", f.format_text_color())?;
                } else {
                    writeln!(output, "{}", f.format_text())?;
                }
            }
            write_stdout(&output, UsageOutputMode::Text, invocation)?;
        }
        OutputFormat::Json => {
            let errors = findings
                .iter()
                .filter(|f| f.severity == RuleSeverity::Error)
                .count();
            let warnings = findings
                .iter()
                .filter(|f| f.severity == RuleSeverity::Warn)
                .count();
            // Findings, not a projection, so no size hint — `check` reports what
            // the graph says rather than handing back a slice of it.
            let mut output = serde_json::to_value(policy::CheckResult {
                diagnostics: &findings,
                summary: policy::CheckSummary { errors, warnings },
            })?;
            if OutputMode::Envelope.embeds_hints() {
                attach_hints(&mut output, hints, invocation)?;
            }
            write_stdout_line(
                &serde_json::to_string_pretty(&output)?,
                UsageOutputMode::Json,
                invocation,
            )?;
        }
    }

    Ok(policy::check_status(&findings).code())
}

/// Refuse a start directory that cannot be a graph root: one that is not a
/// directory, or one with a `.drft` component, whose walk would read drft's
/// own state as nodes.
fn validate_root(root: &Path) -> Result<()> {
    if !root.is_dir() {
        anyhow::bail!("not a directory: {}", root.display());
    }
    if root
        .components()
        .any(|component| component.as_os_str() == layout::STATE_DIR)
    {
        anyhow::bail!(
            "{} is inside a {} directory, which holds drft's own state and is never a graph root",
            root.display(),
            layout::STATE_DIR
        );
    }
    Ok(())
}
