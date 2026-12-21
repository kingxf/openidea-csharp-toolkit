use std::collections::BTreeSet;

use openidea_plugin::{Error, Invocation, Location, PickItem, Project, SymbolInfo, host};

use crate::solution;

const RESULT_LIMIT: u32 = 200;

pub(crate) fn run(id: &str, ctx: &Invocation) -> Result<Option<String>, Error> {
    let project = ctx
        .project()
        .ok_or("Open a .NET workspace to navigate source.")?;
    if id == "navigate.symbol" {
        return find_symbol(&project);
    }
    let editor = ctx
        .editor()
        .ok_or("Open a C#, F#, or Visual Basic source file first.")?;
    let path = editor.path();
    if !is_source(&path) {
        return Err("Open a C#, F#, or Visual Basic source file first.".into());
    }
    if id == "navigate.structure" {
        let mut symbols = project
            .lsp_document_symbols(&path)
            .map_err(semantic_error)?;
        symbols.sort_by_key(|symbol| symbol.location.range.start);
        return pick_symbol("File Structure", symbols, true);
    }
    let position = editor
        .selections()?
        .first()
        .ok_or("Place the caret on a symbol first.")?
        .end;
    let (title, locations) = match id {
        "navigate.definition" => ("Go to Definition", project.lsp_definition(&path, position)),
        "navigate.implementation" => (
            "Go to Implementation",
            project.lsp_implementations(&path, position),
        ),
        "navigate.usages" => (
            "Find Usages",
            project.lsp_references(&path, position, RESULT_LIMIT),
        ),
        _ => return Err(Error::NotFound(format!("command {id}"))),
    };
    let mut seen = BTreeSet::new();
    let mut locations = locations.map_err(semantic_error)?;
    let capped = id == "navigate.usages" && locations.len() >= RESULT_LIMIT as usize;
    locations.retain(|loc| seen.insert((loc.path.clone(), loc.range)));
    if locations.is_empty() {
        return Ok(Some(format!(
            "{title}: no results from the language server."
        )));
    }
    if locations.len() == 1 && id != "navigate.usages" {
        open(&locations[0])?;
        return Ok(None);
    }
    let rows = locations
        .into_iter()
        .map(|loc| (display_path(&loc), loc.path.clone(), loc));
    let title = if capped {
        format!("{title} (up to {RESULT_LIMIT} results)")
    } else {
        title.into()
    };
    pick_location(&title, rows)?;
    Ok(None)
}

fn find_symbol(project: &Project) -> Result<Option<String>, Error> {
    let Some(query) = host::input("Find .NET symbol", None)? else {
        return Ok(None);
    };
    let query = query.trim();
    if query.is_empty() {
        return Ok(None);
    }
    // The host limit applies before filtering; allow room for symbols from other languages.
    let symbols = project
        .symbols(query, 1000)?
        .into_iter()
        .filter(|symbol| is_source(&symbol.location.path))
        .take(RESULT_LIMIT as usize)
        .collect();
    pick_symbol("Go to Symbol", symbols, false)
}

fn pick_symbol(
    title: &str,
    symbols: Vec<SymbolInfo>,
    semantic: bool,
) -> Result<Option<String>, Error> {
    if symbols.is_empty() {
        let source = if semantic {
            "language server"
        } else {
            "workspace index"
        };
        return Ok(Some(format!("{title}: no .NET symbols from the {source}.")));
    }
    pick_location(
        title,
        symbols.into_iter().map(|symbol| {
            let label = match symbol.container {
                Some(container) if !container.is_empty() => format!("{container}.{}", symbol.name),
                _ => symbol.name,
            };
            let desc = format!("{}  |  {}", symbol.kind, display_path(&symbol.location));
            (label, desc, symbol.location)
        }),
    )?;
    Ok(None)
}

fn pick_location(
    title: &str,
    rows: impl IntoIterator<Item = (String, String, Location)>,
) -> Result<(), Error> {
    let (items, locations): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .enumerate()
        .map(|(i, (label, desc, loc))| {
            (
                PickItem::new(&i.to_string(), &label).description(&desc),
                loc,
            )
        })
        .unzip();
    if let Some(key) = host::pick(title, &items)? {
        let loc = key
            .parse::<usize>()
            .ok()
            .and_then(|i| locations.get(i))
            .ok_or("Invalid navigation result.")?;
        open(loc)?;
    }
    Ok(())
}

fn display_path(loc: &Location) -> String {
    format!(
        "{}:{}:{}",
        solution::name(&loc.path),
        loc.range.start.line.saturating_add(1),
        loc.range.start.character.saturating_add(1)
    )
}

fn open(loc: &Location) -> Result<(), Error> {
    host::open_editor(&loc.path, Some(loc.range))
}

fn is_source(path: &str) -> bool {
    matches!(
        solution::extension(path).as_str(),
        "cs" | "csx" | "fs" | "fsi" | "fsx" | "vb"
    )
}

fn semantic_error(error: Error) -> Error {
    match error {
        Error::Denied(_) | Error::NotFound(_) => format!("{error}. Enable Code semantics for this plugin in a trusted workspace and configure an OpenIDEA language server for this file.").into(),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{Position, Range, mock::MockHost};

    fn location(path: &str, line: u32) -> Location {
        Location {
            path: path.into(),
            range: Range::new(Position::new(line, 0), Position::new(line, 3)),
        }
    }

    fn symbol(path: &str, line: u32) -> SymbolInfo {
        SymbolInfo {
            name: "Use".into(),
            kind: "method".into(),
            container: Some("Example".into()),
            location: location(path, line),
        }
    }

    #[test]
    fn go_to_symbol_uses_index_and_skips_non_dotnet_results() {
        let host = MockHost::install().with_capabilities(&["project.read", "editor.read"]);
        let target = "/project/Example.cs";
        host.add_file(target, "// declaration follows\nUse");
        host.set_symbols(
            "/project",
            vec![symbol("/project/index.ts", 0), symbol(target, 1)],
        );
        host.answer_next_prompt(Some(&["Use"]));
        host.answer_next_prompt(Some(&["0"]));
        assert_eq!(run("navigate.symbol", &host.invocation()), Ok(None));
        let editor = host.invocation().editor().unwrap();
        assert_eq!(editor.path(), target);
        assert_eq!(editor.selections().unwrap(), [location(target, 1).range]);
    }

    #[test]
    fn file_structure_follows_source_order_and_cancellation_does_not_move_caret() {
        let host = MockHost::install();
        let target = "/project/Example.fs";
        host.add_file(target, "let first = 1\nlet second = 2");
        host.open_editor(
            target,
            "fsharp",
            "let first = 1\nlet second = 2",
            &[(1, 4, 1, 4)],
        );
        host.set_lsp_document_symbols(
            "/project",
            target,
            vec![symbol(target, 1), symbol(target, 0)],
        );
        host.answer_next_prompt(None);
        assert_eq!(run("navigate.structure", &host.invocation()), Ok(None));
        assert_eq!(
            host.invocation().editor().unwrap().selections().unwrap()[0].start,
            Position::new(1, 4)
        );
        host.answer_next_prompt(Some(&["0"]));
        assert_eq!(run("navigate.structure", &host.invocation()), Ok(None));
        assert_eq!(
            host.invocation().editor().unwrap().selections().unwrap(),
            [location(target, 0).range]
        );
    }

    #[test]
    fn definition_and_usages_lookup_the_invocation_caret() {
        let host = MockHost::install();
        let source = "/project/A.cs";
        let destination = "/project/B.cs";
        host.add_file(source, "Call();");
        host.add_file(destination, "// declaration follows\nCall");
        host.open_editor(source, "csharp", "Call();", &[(0, 0, 0, 2)]);
        let at = Position::new(0, 2);
        host.set_lsp_definition("/project", source, at, vec![location(destination, 1)]);
        assert_eq!(run("navigate.definition", &host.invocation()), Ok(None));
        assert_eq!(host.invocation().editor().unwrap().path(), destination);
        host.open_editor(source, "csharp", "Call();", &[(0, 2, 0, 2)]);
        host.set_lsp_references(
            "/project",
            source,
            at,
            vec![
                location(source, 0),
                location(source, 0),
                location(destination, 1),
            ],
        );
        host.answer_next_prompt(Some(&["1"]));
        assert_eq!(run("navigate.usages", &host.invocation()), Ok(None));
        assert_eq!(host.invocation().editor().unwrap().path(), destination);
    }

    #[test]
    fn missing_semantics_permission_has_actionable_feedback() {
        let host = MockHost::install().with_capabilities(&["project.read", "editor.read"]);
        host.open_editor(
            "/project/Example.vb",
            "vb",
            "Class Example\nEnd Class",
            &[(0, 7, 0, 7)],
        );
        let error = run("navigate.structure", &host.invocation())
            .unwrap_err()
            .to_string();
        assert!(error.contains("Enable Code semantics"));
        assert!(error.contains("language server"));
    }
}
