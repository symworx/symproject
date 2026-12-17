// Copyright (c) 2026, Nathaniel T. Berry
// Licensed under the Apache License, Version 2.0.

//! `symproject setup`. Arrow keys on a terminal; the direct commands otherwise.

use std::{
    io::{
        self,
        BufRead,
        IsTerminal,
        Write,
    },
    path::Path,
};

use crate::{
    catalog::{
        Catalog,
        CatalogChoice,
    },
    error::{
        Error,
        Result,
    },
    labs::{
        self,
        LabEntry,
    },
    scaffold::{
        self,
        NewProject,
    },
    term_menu::{
        self,
        Choice,
        MenuFail,
    },
};

const START: [&str; 3] = ["new project", "lab file", "quit"];

enum Flow {
    Continue,
    Stop,
}

enum Pick<T> {
    Chosen(T),
    Back,
    End,
}

pub fn run(root: &Path, cwd: &Path) -> Result<()> {
    let labs = labs::labs_dir()?;
    let stdin_tty = io::stdin().is_terminal();
    let stdout_tty = io::stdout().is_terminal();
    if stdin_tty && stdout_tty && term_menu::raw_mode_works() {
        return run_arrows(root, cwd, &labs);
    }
    run_lines(
        root,
        cwd,
        &labs,
        stdin_tty && stdout_tty,
        &mut io::stdin().lock(),
        &mut io::stdout(),
    )
}

pub(crate) fn run_lines(
    root: &Path,
    cwd: &Path,
    labs_dir: &Path,
    interactive: bool,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<()> {
    let catalog = load_catalog(root)?;
    if !interactive {
        return print_shortcuts(out, cwd, &catalog);
    }
    write_intro(out, is_project(cwd))?;
    if is_project(cwd) {
        return paper_in_project(root, cwd, &catalog, reader, out);
    }
    loop {
        for action in START {
            writeln!(out, "{action}")?;
        }
        let choice = match prompt(out, reader, "> ")? {
            None => return Ok(()),
            Some(value) => value.to_ascii_lowercase(),
        };
        let flow = match choice.as_str() {
            "new" | "project" | "new project" => project_lines(root, cwd, labs_dir, &catalog, reader, out)?,
            "lab" | "labs" | "lab file" => {
                if let Err(err) = labs::run_labs(labs_dir, true, reader, out) {
                    writeln!(out, "error: {err}")?;
                }
                Flow::Continue
            }
            "quit" | "q" | "" => return Ok(()),
            other => {
                writeln!(out, "choose new project, lab file, or quit (got '{other}')")?;
                Flow::Continue
            }
        };
        if matches!(flow, Flow::Stop) {
            return Ok(());
        }
    }
}

fn run_arrows(root: &Path, cwd: &Path, labs_dir: &Path) -> Result<()> {
    let catalog = load_catalog(root)?;
    {
        let mut out = io::stdout();
        write_intro(&mut out, is_project(cwd))?;
        writeln!(out, "Arrow keys move. Enter selects. q or Ctrl-C quits.")?;
        writeln!(out)?;
    }
    if is_project(cwd) {
        let mut reader = io::stdin().lock();
        let mut out = io::stdout();
        return paper_in_project(root, cwd, &catalog, &mut reader, &mut out);
    }
    loop {
        let choice = {
            let mut out = io::stdout();
            match term_menu::select_index(&mut out, &START).map_err(menu_error)? {
                Choice::Chosen(index) => START[index],
                Choice::Back | Choice::Quit => return Ok(()),
            }
        };
        let flow = match choice {
            "new project" => project_arrows(root, cwd, labs_dir, &catalog)?,
            "lab file" => {
                labs::run_labs_interactive(labs_dir)?;
                Flow::Continue
            }
            "quit" => return Ok(()),
            _ => Flow::Continue,
        };
        if matches!(flow, Flow::Stop) {
            return Ok(());
        }
    }
}

fn write_intro(out: &mut impl Write, in_project: bool) -> Result<()> {
    if in_project {
        writeln!(out, "Setup adds a paper to this project.")?;
        writeln!(out, "Direct command: symproject paper <slug> --title \"...\".")?;
    } else {
        writeln!(out, "Setup writes a research project, or opens the lab menu.")?;
        writeln!(
            out,
            "Direct commands: symproject new, symproject paper, symproject labs."
        )?;
        writeln!(
            out,
            "The import name under src/ is the directory name with '-' changed to '_'."
        )?;
    }
    writeln!(out)?;
    Ok(())
}

fn print_shortcuts(out: &mut impl Write, cwd: &Path, catalog: &Catalog) -> Result<()> {
    if is_project(cwd) {
        writeln!(out, "{}", shortcut("paper:", "symproject paper <slug> --title \"...\""))?;
        return Ok(());
    }
    writeln!(out, "{}", shortcut("project:", "symproject new <name> --title \"...\""))?;
    let default = catalog.default_runtime();
    for runtime in catalog.runtimes() {
        if runtime.name == default.name {
            continue;
        }
        writeln!(
            out,
            "{}",
            shortcut(
                "runtime:",
                &format!("symproject new <name> --title \"...\" --runtime {}", runtime.name)
            )
        )?;
    }
    writeln!(
        out,
        "{}",
        shortcut("lab:", "symproject new <name> --title \"...\" --lab <name>")
    )?;
    writeln!(out, "{}", shortcut("paper:", "symproject paper <slug> --title \"...\""))?;
    writeln!(out, "{}", shortcut("labs:", "symproject labs"))?;
    Ok(())
}

fn shortcut(label: &str, command: &str) -> String {
    format!("{label:<10}{command}")
}

fn project_lines(
    root: &Path,
    cwd: &Path,
    labs_dir: &Path,
    catalog: &Catalog,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Flow> {
    write_shape(out, catalog)?;
    let Some(name) = prompt_required(out, reader, "Directory name")? else {
        return Ok(Flow::Stop);
    };
    if !scaffold::valid_slug(&name) {
        writeln!(out, "error: {}", Error::InvalidProjectName(name))?;
        return Ok(Flow::Continue);
    }
    let Some(title) = prompt_required(out, reader, "Title")? else {
        return Ok(Flow::Stop);
    };
    let runtime = match choose_runtime_lines(out, reader, catalog)? {
        Pick::Chosen(runtime) => runtime,
        Pick::Back => return Ok(Flow::Continue),
        Pick::End => return Ok(Flow::Stop),
    };
    let lab = match choose_lab_lines(labs_dir, catalog, reader, out)? {
        Pick::Chosen(lab) => lab,
        Pick::Back => return Ok(Flow::Continue),
        Pick::End => return Ok(Flow::Stop),
    };
    let package = if package_needed(&name) {
        match prompt_package(out, reader, &name)? {
            Pick::Chosen(package) => Some(package),
            Pick::Back => return Ok(Flow::Continue),
            Pick::End => return Ok(Flow::Stop),
        }
    } else {
        None
    };
    finish_project(
        root,
        cwd,
        catalog,
        &ProjectAnswers {
            name: &name,
            title: &title,
            runtime: &runtime,
            lab: lab.as_ref(),
            package: package.as_deref(),
        },
        reader,
        out,
    )
}

fn project_arrows(root: &Path, cwd: &Path, labs_dir: &Path, catalog: &Catalog) -> Result<Flow> {
    {
        let mut out = io::stdout();
        write_shape(&mut out, catalog)?;
    }
    let (name, title) = {
        let mut reader = io::stdin().lock();
        let mut out = io::stdout();
        let Some(name) = prompt_required(&mut out, &mut reader, "Directory name")? else {
            return Ok(Flow::Stop);
        };
        if !scaffold::valid_slug(&name) {
            writeln!(out, "error: {}", Error::InvalidProjectName(name))?;
            return Ok(Flow::Continue);
        }
        let Some(title) = prompt_required(&mut out, &mut reader, "Title")? else {
            return Ok(Flow::Stop);
        };
        (name, title)
    };
    let runtime = {
        let mut out = io::stdout();
        match choose_runtime_arrows(&mut out, catalog)? {
            Pick::Chosen(runtime) => runtime,
            Pick::Back => return Ok(Flow::Continue),
            Pick::End => return Ok(Flow::Stop),
        }
    };
    let lab = match choose_lab_arrows(labs_dir, catalog)? {
        Pick::Chosen(lab) => lab,
        Pick::Back => return Ok(Flow::Continue),
        Pick::End => return Ok(Flow::Stop),
    };
    let package = if package_needed(&name) {
        let mut reader = io::stdin().lock();
        let mut out = io::stdout();
        match prompt_package(&mut out, &mut reader, &name)? {
            Pick::Chosen(package) => Some(package),
            Pick::Back => return Ok(Flow::Continue),
            Pick::End => return Ok(Flow::Stop),
        }
    } else {
        None
    };
    let mut reader = io::stdin().lock();
    let mut out = io::stdout();
    finish_project(
        root,
        cwd,
        catalog,
        &ProjectAnswers {
            name: &name,
            title: &title,
            runtime: &runtime,
            lab: lab.as_ref(),
            package: package.as_deref(),
        },
        &mut reader,
        &mut out,
    )
}

struct ProjectAnswers<'a> {
    name: &'a str,
    title: &'a str,
    runtime: &'a str,
    lab: Option<&'a LabEntry>,
    package: Option<&'a str>,
}

fn finish_project(
    root: &Path,
    cwd: &Path,
    catalog: &Catalog,
    answers: &ProjectAnswers<'_>,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Flow> {
    let outdir = cwd.join(answers.name);
    let result = scaffold::scaffold(
        root,
        &NewProject {
            project_name: answers.name.to_string(),
            outdir: outdir.clone(),
            title: answers.title.to_string(),
            package: answers.package.map(str::to_string),
            shape: None,
            runtime: Some(answers.runtime.to_string()),
            org: None,
            preset: None,
            github_org: None,
            lab: answers.lab.map(|entry| entry.path.clone()),
            paper: None,
            paper_title: None,
            with_agents: true,
            adapters: None,
            migration_docs: true,
        },
    );
    if let Err(err) = result {
        writeln!(out, "error: {err}")?;
        return Ok(Flow::Continue);
    }
    let lab_name = answers.lab.map(|entry| entry.name.as_str());
    writeln!(
        out,
        ">>> {}",
        project_command(
            answers.name,
            answers.title,
            answers.runtime,
            &catalog.default_runtime().name,
            answers.package,
            lab_name
        )
    )?;
    write_paper(out, catalog)?;
    match confirm(out, reader, "Add a paper?")? {
        None => Ok(Flow::Stop),
        Some(false) => Ok(Flow::Continue),
        Some(true) => add_paper_answer(root, &outdir, Some(answers.name), reader, out),
    }
}

fn paper_in_project(
    root: &Path,
    dir: &Path,
    catalog: &Catalog,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<()> {
    write_paper(out, catalog)?;
    add_paper_answer(root, dir, None, reader, out).map(|_| ())
}

fn add_paper_answer(
    root: &Path,
    dir: &Path,
    project_name: Option<&str>,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Flow> {
    let (slug, title) = match ask_paper(out, reader)? {
        Pick::Chosen(paper) => paper,
        Pick::Back => return Ok(Flow::Continue),
        Pick::End => return Ok(Flow::Stop),
    };
    if let Err(err) = scaffold::add_paper(root, dir, &slug, &title) {
        writeln!(out, "error: {err}")?;
        return Ok(Flow::Continue);
    }
    writeln!(out, ">>> {}", paper_command(&slug, &title, project_name))?;
    Ok(Flow::Continue)
}

fn write_shape(out: &mut impl Write, catalog: &Catalog) -> Result<()> {
    let shape = catalog.default_shape();
    writeln!(out, "Shape:")?;
    write_choice(out, &shape.name, &shape.description, "")?;
    writeln!(out)?;
    Ok(())
}

fn write_paper(out: &mut impl Write, catalog: &Catalog) -> Result<()> {
    writeln!(out, "Paper:")?;
    writeln!(out, "  {}", catalog.paper_description())?;
    writeln!(out)?;
    Ok(())
}

fn write_runtimes(out: &mut impl Write, catalog: &Catalog) -> Result<()> {
    let default = catalog.default_runtime();
    writeln!(out, "Runtimes:")?;
    for runtime in runtime_menu(catalog) {
        let suffix = if runtime.name == default.name { " (default)" } else { "" };
        write_choice(out, &runtime.name, &runtime.description, suffix)?;
    }
    writeln!(out)?;
    Ok(())
}

fn write_choice(out: &mut impl Write, name: &str, description: &str, suffix: &str) -> Result<()> {
    writeln!(out, "  {name:<12} {description}{suffix}")?;
    Ok(())
}

fn runtime_menu(catalog: &Catalog) -> Vec<CatalogChoice> {
    let default = catalog.default_runtime().name;
    let mut runtimes = catalog.runtimes();
    runtimes.sort_by(|left, right| (left.name != default, &left.name).cmp(&(right.name != default, &right.name)));
    runtimes
}

/// `Pick::End` is EOF. `Pick::Back` returns to the first menu.
fn choose_runtime_lines(out: &mut impl Write, reader: &mut impl BufRead, catalog: &Catalog) -> Result<Pick<String>> {
    let default = catalog.default_runtime().name;
    let known = catalog.runtimes();
    loop {
        write_runtimes(out, catalog)?;
        let choice = match prompt(out, reader, &format!("Runtime [{default}]: "))? {
            None => return Ok(Pick::End),
            Some(value) => value,
        };
        if choice.is_empty() {
            return Ok(Pick::Chosen(default));
        }
        if choice.eq_ignore_ascii_case("quit") || choice.eq_ignore_ascii_case("q") {
            return Ok(Pick::Back);
        }
        if let Some(runtime) = known.iter().find(|runtime| runtime.name.eq_ignore_ascii_case(&choice)) {
            return Ok(Pick::Chosen(runtime.name.clone()));
        }
        let names = known
            .iter()
            .map(|runtime| runtime.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "choose {names}, or a blank line for {default} (got '{choice}')")?;
    }
}

fn choose_runtime_arrows(out: &mut impl Write, catalog: &Catalog) -> Result<Pick<String>> {
    write_runtimes(out, catalog)?;
    let runtimes = runtime_menu(catalog);
    let mut items: Vec<String> = runtimes.iter().map(|runtime| runtime.name.clone()).collect();
    items.push("quit".to_string());
    match term_menu::select_index(out, &items).map_err(menu_error)? {
        Choice::Chosen(index) if index + 1 == items.len() => Ok(Pick::Back),
        Choice::Chosen(index) => Ok(Pick::Chosen(runtimes[index].name.clone())),
        Choice::Back => Ok(Pick::Back),
        Choice::Quit => Ok(Pick::End),
    }
}

/// `Chosen(None)` is no lab line. `Chosen(Some)` is a lab file.
fn choose_lab_lines(
    labs_dir: &Path,
    catalog: &Catalog,
    reader: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Pick<Option<LabEntry>>> {
    loop {
        let labs = labs::list_labs(labs_dir)?;
        write_labs(out, catalog, &labs)?;
        for item in lab_items(&labs) {
            writeln!(out, "{item}")?;
        }
        let choice = match prompt(out, reader, "Lab: ")? {
            None => return Ok(Pick::End),
            Some(value) => value,
        };
        if choice.is_empty() {
            writeln!(out, "choose a lab, no lab line, create a lab, or quit")?;
            continue;
        }
        if choice.eq_ignore_ascii_case("quit") || choice.eq_ignore_ascii_case("q") {
            return Ok(Pick::Back);
        }
        if let Some(entry) = labs.into_iter().find(|entry| entry.name.eq_ignore_ascii_case(&choice)) {
            return Ok(Pick::Chosen(Some(entry)));
        }
        if choice.eq_ignore_ascii_case("no lab line")
            || choice.eq_ignore_ascii_case("no")
            || choice.eq_ignore_ascii_case("none")
        {
            return Ok(Pick::Chosen(None));
        }
        if choice.eq_ignore_ascii_case("create a lab") || choice.eq_ignore_ascii_case("create") {
            if let Err(err) = labs::create_interactive(labs_dir, reader, out) {
                writeln!(out, "error: {err}")?;
            }
            continue;
        }
        writeln!(out, "choose a lab, no lab line, create a lab, or quit (got '{choice}')")?;
    }
}

fn choose_lab_arrows(labs_dir: &Path, catalog: &Catalog) -> Result<Pick<Option<LabEntry>>> {
    loop {
        let labs = labs::list_labs(labs_dir)?;
        let items = lab_items(&labs);
        let choice = {
            let mut out = io::stdout();
            write_labs(&mut out, catalog, &labs)?;
            term_menu::select_index(&mut out, &items).map_err(menu_error)?
        };
        match choice {
            Choice::Back => return Ok(Pick::Back),
            Choice::Quit => return Ok(Pick::End),
            Choice::Chosen(index) if items[index] == "quit" => return Ok(Pick::Back),
            Choice::Chosen(index) if items[index] == "no lab line" => return Ok(Pick::Chosen(None)),
            Choice::Chosen(index) if items[index] == "create a lab" => {
                let mut reader = io::stdin().lock();
                let mut out = io::stdout();
                if let Err(err) = labs::create_interactive(labs_dir, &mut reader, &mut out) {
                    writeln!(out, "error: {err}")?;
                }
            }
            Choice::Chosen(index) => {
                let Some(entry) = labs.into_iter().nth(index) else {
                    return Err(Error::Msg("menu index was out of range".into()));
                };
                return Ok(Pick::Chosen(Some(entry)));
            }
        }
    }
}

fn lab_items(labs: &[LabEntry]) -> Vec<String> {
    let mut items: Vec<String> = labs.iter().map(|entry| entry.name.clone()).collect();
    items.push("no lab line".to_string());
    items.push("create a lab".to_string());
    items.push("quit".to_string());
    items
}

fn write_labs(out: &mut impl Write, catalog: &Catalog, labs: &[LabEntry]) -> Result<()> {
    let org = catalog.default_org();
    writeln!(out, "Lab:")?;
    write_choice(out, "no lab line", &org.description, "")?;
    for entry in labs {
        write_choice(out, &entry.name, &labs::summary(&entry.lab), "")?;
    }
    write_choice(
        out,
        "create a lab",
        "Write a lab file, then choose it from this list",
        "",
    )?;
    writeln!(out)?;
    Ok(())
}

fn prompt_package(out: &mut impl Write, reader: &mut impl BufRead, name: &str) -> Result<Pick<String>> {
    writeln!(out, "error: {}", Error::PackageNeedsFlag(name.to_string()))?;
    loop {
        match prompt(out, reader, "Import name: ")? {
            None => return Ok(Pick::End),
            Some(value) if value.is_empty() => writeln!(out, "Import name is required")?,
            Some(value) if scaffold::valid_package(&value) => return Ok(Pick::Chosen(value)),
            Some(value) => writeln!(out, "error: {}", Error::InvalidPackageName(value))?,
        }
    }
}

fn package_needed(name: &str) -> bool {
    !scaffold::valid_package(&name.replace('-', "_"))
}

fn ask_paper(out: &mut impl Write, reader: &mut impl BufRead) -> Result<Pick<(String, String)>> {
    let slug = match prompt(out, reader, "Paper slug: ")? {
        None => return Ok(Pick::End),
        Some(value) if value.is_empty() => return Ok(Pick::Back),
        Some(value) => value,
    };
    if !scaffold::valid_slug(&slug) {
        writeln!(out, "error: {}", Error::InvalidPaperSlug(slug))?;
        return Ok(Pick::Back);
    }
    loop {
        match prompt(out, reader, "Paper title: ")? {
            None => return Ok(Pick::End),
            Some(value) if !value.is_empty() => return Ok(Pick::Chosen((slug, value))),
            Some(_) => writeln!(out, "Paper title is required")?,
        }
    }
}

fn confirm(out: &mut impl Write, reader: &mut impl BufRead, label: &str) -> Result<Option<bool>> {
    let answer = match prompt(out, reader, &format!("{label} [y/N] "))? {
        None => return Ok(None),
        Some(value) => value.to_ascii_lowercase(),
    };
    Ok(Some(matches!(answer.as_str(), "y" | "yes")))
}

fn prompt_required(out: &mut impl Write, reader: &mut impl BufRead, label: &str) -> Result<Option<String>> {
    loop {
        match prompt(out, reader, &format!("{label}: "))? {
            None => return Ok(None),
            Some(value) if !value.is_empty() => return Ok(Some(value)),
            Some(_) => writeln!(out, "{label} is required")?,
        }
    }
}

fn prompt(out: &mut impl Write, reader: &mut impl BufRead, label: &str) -> Result<Option<String>> {
    write!(out, "{label}")?;
    out.flush()?;
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

fn is_project(cwd: &Path) -> bool {
    cwd.join(".symproject.yaml").is_file()
}

fn load_catalog(root: &Path) -> Result<Catalog> {
    Catalog::load(&root.join("catalog.yaml"))
}

fn project_command(
    name: &str,
    title: &str,
    runtime: &str,
    default_runtime: &str,
    package: Option<&str>,
    lab: Option<&str>,
) -> String {
    let mut parts = vec!["symproject".to_string(), "new".to_string(), token(name)];
    parts.push("--title".to_string());
    parts.push(quote(title));
    if let Some(package) = package {
        parts.push("--package".to_string());
        parts.push(token(package));
    }
    if runtime != default_runtime {
        parts.push("--runtime".to_string());
        parts.push(token(runtime));
    }
    if let Some(lab) = lab {
        parts.push("--lab".to_string());
        parts.push(token(lab));
    }
    parts.join(" ")
}

fn paper_command(slug: &str, title: &str, project: Option<&str>) -> String {
    let mut parts = vec!["symproject".to_string(), "paper".to_string(), token(slug)];
    if let Some(project) = project {
        parts.push(token(project));
    }
    parts.push("--title".to_string());
    parts.push(quote(title));
    parts.join(" ")
}

fn token(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if plain { value.to_string() } else { quote(value) }
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn menu_error(err: MenuFail) -> Error {
    match err {
        MenuFail::NotATerminal => Error::Msg("terminal raw mode unavailable".into()),
        MenuFail::Io(err) => Error::Io(err),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::Cursor,
        path::PathBuf,
    };

    use super::*;
    use crate::scaffold::NewProject;

    fn kit() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn lines(cwd: &Path, labs_dir: &Path, input: &str) -> String {
        let mut reader = Cursor::new(input);
        let mut out = Vec::new();
        run_lines(&kit(), cwd, labs_dir, true, &mut reader, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn write_lab(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("cog-neuro.yml"),
            "version: 1\ngithub_org: cog-neuro\nlab_name: Cog Neuro\nlab_url: https://example.edu/cog\ninstitution_name: State University\n",
        )
        .unwrap();
    }

    #[test]
    fn plain_setup_prints_commands_and_exits() {
        let tmp = tempfile::tempdir().unwrap();
        let mut reader = Cursor::new("new\n");
        let mut out = Vec::new();
        run_lines(
            &kit(),
            tmp.path(),
            &tmp.path().join("labs"),
            false,
            &mut reader,
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("project:  symproject new <name> --title \"...\""),
            "{text}"
        );
        assert!(
            text.contains("runtime:  symproject new <name> --title \"...\" --runtime none"),
            "{text}"
        );
        assert!(
            text.contains("lab:      symproject new <name> --title \"...\" --lab <name>"),
            "{text}"
        );
        assert!(
            text.contains("paper:    symproject paper <slug> --title \"...\""),
            "{text}"
        );
        assert!(text.contains("labs:     symproject labs"), "{text}");
        assert!(!text.contains("Directory name"), "{text}");
        assert!(!text.contains("Runtime ["), "{text}");
        assert!(!text.contains("symproject add"), "{text}");
    }

    #[test]
    fn plain_setup_inside_a_project_prints_only_paper() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(".symproject.yaml"), "version: 1\n").unwrap();
        let mut reader = Cursor::new("");
        let mut out = Vec::new();
        run_lines(
            &kit(),
            tmp.path(),
            &tmp.path().join("labs"),
            false,
            &mut reader,
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("paper:    symproject paper <slug> --title \"...\""),
            "{text}"
        );
        assert!(!text.contains("symproject new"), "{text}");
        assert!(!text.contains("symproject labs"), "{text}");
    }

    #[test]
    fn line_menu_rejects_unknown_then_quits() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(tmp.path(), &tmp.path().join("labs"), "create\nquit\n");
        assert!(
            text.contains("choose new project, lab file, or quit (got 'create')"),
            "{text}"
        );
    }

    #[test]
    fn line_project_writes_uv_without_a_lab() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(
            tmp.path(),
            &tmp.path().join("labs"),
            "new project\ndemo-study\nDemo study\n\nno lab line\nn\nquit\n",
        );
        let project = tmp.path().join("demo-study");
        assert!(project.join("pyproject.toml").is_file(), "{text}");
        assert!(project.join(".symproject.yaml").is_file(), "{text}");
        assert!(project.join("README.md").is_file(), "{text}");
        let readme = fs::read_to_string(project.join("README.md")).unwrap();
        assert!(!readme.contains("lab.example"), "{readme}");
        let sidecar = fs::read_to_string(project.join(".symproject.yaml")).unwrap();
        assert!(sidecar.contains("org: none"), "{sidecar}");
        let catalog = Catalog::load(&kit().join("catalog.yaml")).unwrap();
        assert!(text.contains(&catalog.default_shape().description), "{text}");
        assert!(text.contains(&catalog.default_runtime().description), "{text}");
        assert!(text.contains(&catalog.default_org().description), "{text}");
        assert!(
            text.contains(">>> symproject new demo-study --title \"Demo study\""),
            "{text}"
        );
        assert!(!text.contains("--runtime"), "{text}");
        assert!(!text.contains("--lab"), "{text}");
        assert!(!text.contains("--org"), "{text}");
    }

    #[test]
    fn line_project_can_choose_runtime_none() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(
            tmp.path(),
            &tmp.path().join("labs"),
            "new\ndemo-study\nDemo study\nnone\nno\nn\nquit\n",
        );
        let project = tmp.path().join("demo-study");
        assert!(project.join("README.md").is_file(), "{text}");
        assert!(!project.join("pyproject.toml").exists(), "{text}");
        let catalog = Catalog::load(&kit().join("catalog.yaml")).unwrap();
        let none = catalog
            .runtimes()
            .into_iter()
            .find(|runtime| runtime.name == "none")
            .unwrap();
        assert!(text.contains(&none.description), "{text}");
        assert!(
            text.contains(">>> symproject new demo-study --title \"Demo study\" --runtime none"),
            "{text}"
        );
    }

    #[test]
    fn line_project_stamps_a_lab_file() {
        let tmp = tempfile::tempdir().unwrap();
        let labs_dir = tmp.path().join("labs");
        write_lab(&labs_dir);
        let text = lines(
            tmp.path(),
            &labs_dir,
            "new\nchp-coupling\nCHP coupling\n\ncog-neuro\nn\nquit\n",
        );
        let readme = fs::read_to_string(tmp.path().join("chp-coupling/README.md")).unwrap();
        assert!(
            readme.contains("Lab: [Cog Neuro](https://example.edu/cog), State University."),
            "{readme}"
        );
        assert!(readme.contains("github.com/cog-neuro/chp-coupling"), "{readme}");
        assert!(text.contains("Cog Neuro, State University"), "{text}");
        assert!(
            text.contains(">>> symproject new chp-coupling --title \"CHP coupling\" --lab cog-neuro"),
            "{text}"
        );
        assert!(!text.contains("--runtime"), "{text}");
        assert!(!text.contains("--org"), "{text}");
    }

    #[test]
    fn line_project_can_add_a_first_paper() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(
            tmp.path(),
            &tmp.path().join("labs"),
            "new\ndemo-study\nDemo study\n\nno\ny\nmultirate-fusion\nMultirate fusion\nquit\n",
        );
        let paper = tmp.path().join("demo-study/papers/multirate-fusion/manuscript.md");
        assert!(paper.is_file(), "{text}");
        let catalog = Catalog::load(&kit().join("catalog.yaml")).unwrap();
        assert!(text.contains(catalog.paper_description()), "{text}");
        assert!(
            text.contains(">>> symproject new demo-study --title \"Demo study\""),
            "{text}"
        );
        assert!(
            text.contains(">>> symproject paper multirate-fusion demo-study --title \"Multirate fusion\""),
            "{text}"
        );
    }

    #[test]
    fn line_project_asks_for_a_package_when_the_derived_name_is_illegal() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(
            tmp.path(),
            &tmp.path().join("labs"),
            "new\n1study\nStudy One\n\nno\npkg\nn\nquit\n",
        );
        let project = tmp.path().join("1study");
        assert!(project.join("src/pkg/__init__.py").is_file(), "{text}");
        assert!(!project.join("src/1study").exists(), "{text}");
        assert!(text.contains("pass --package"), "{text}");
        assert!(
            text.contains(">>> symproject new 1study --title \"Study One\" --package pkg"),
            "{text}"
        );
    }

    #[test]
    fn bad_slug_does_not_create_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let text = lines(tmp.path(), &tmp.path().join("labs"), "new\nhas space\nquit\n");
        assert!(text.contains("invalid project name: has space"), "{text}");
        assert!(!tmp.path().join("has space").exists());
        assert!(fs::read_dir(tmp.path()).unwrap().next().is_none());
    }

    #[test]
    fn failed_lab_create_does_not_write_a_project() {
        let tmp = tempfile::tempdir().unwrap();
        let labs_dir = tmp.path().join("labs");
        let text = lines(
            tmp.path(),
            &labs_dir,
            "new\ndemo-study\nDemo study\n\ncreate\n\nquit\nquit\n",
        );
        assert!(
            text.contains("institution name must be a single non-empty line"),
            "{text}"
        );
        assert!(!tmp.path().join("demo-study").exists(), "{text}");
        assert!(!labs_dir.exists() || fs::read_dir(&labs_dir).unwrap().next().is_none());
    }

    #[test]
    fn existing_project_adds_a_paper_and_does_not_scaffold_again() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("demo-study");
        scaffold::scaffold(
            &kit(),
            &NewProject {
                project_name: "demo-study".to_string(),
                outdir: project.clone(),
                title: "Demo study".to_string(),
                package: None,
                shape: None,
                runtime: Some("none".to_string()),
                org: None,
                preset: None,
                github_org: None,
                lab: None,
                paper: None,
                paper_title: None,
                with_agents: false,
                adapters: None,
                migration_docs: false,
            },
        )
        .unwrap();
        fs::write(project.join("KEEP"), "keep").unwrap();
        let text = lines(
            &project,
            &tmp.path().join("labs"),
            "multirate-fusion\nMultirate fusion\n",
        );
        assert!(
            project.join("papers/multirate-fusion/manuscript.md").is_file(),
            "{text}"
        );
        assert_eq!(fs::read_to_string(project.join("KEEP")).unwrap(), "keep");
        assert!(!project.join("pyproject.toml").exists(), "{text}");
        assert!(!text.contains("Directory name"), "{text}");
        assert!(
            text.contains(">>> symproject paper multirate-fusion --title \"Multirate fusion\""),
            "{text}"
        );
        assert!(!text.contains("symproject new"), "{text}");
    }
}
