//! `afc completion <shell>`: a script for a shell, made from the tree.

use clap::{Arg, Command};
use clap_complete::aot::{Bash, Fish, Generator, PowerShell, Zsh, generate};

use super::help::value_name;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Dialect {
    Bash,
    Zsh,
    Fish,
    PowerShell,
}

impl Dialect {
    pub const ALL: [Self; 4] = [Self::Bash, Self::Zsh, Self::Fish, Self::PowerShell];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Zsh => "zsh",
            Self::Fish => "fish",
            Self::PowerShell => "powershell",
        }
    }
}

/// The script for `shell`. It asks nothing and runs nothing: all names and
/// values are in it.
pub(crate) fn script(shell: Dialect, tree: &Command) -> String {
    let tree = visible(tree);
    match shell {
        Dialect::Bash => generated(Bash, tree),
        // After the arguments of `*::` Zsh looks for no more options, and
        // here they may come last: `afc create photos.zip photos/ --level 9`.
        Dialect::Zsh => generated(Zsh, tree).replace("\n'*::", "\n'*:"),
        Dialect::Fish => fish(tree),
        Dialect::PowerShell => powershell(tree),
    }
}

fn generated(generator: impl Generator, mut tree: Command) -> String {
    let mut script = Vec::new();
    generate(generator, &mut tree, "afc", &mut script);
    String::from_utf8(script).expect("the tree has only UTF-8 names")
}

/// The generator for Fish stops at two levels, and `afc mc menu install` has
/// three. The lines for the third come from a tree that starts one level
/// lower, with the first level put back into their condition.
fn fish(tree: Command) -> String {
    let mut script = generated(Fish, tree.clone());
    for group in tree.get_subcommands() {
        for inner in group.get_subcommands().filter(|it| it.has_subcommands()) {
            let here = format!(
                "__fish_afc_using_subcommand {}; and __fish_seen_subcommand_from {}",
                group.get_name(),
                inner.get_name()
            );
            let names: Vec<_> = inner.get_subcommands().map(Command::get_name).collect();
            script = script.replace(
                &format!("{here}\""),
                &format!(
                    "{here}; and not __fish_seen_subcommand_from {}\"",
                    names.join(" ")
                ),
            );
            let lower = Command::new("afc")
                .disable_help_flag(true)
                .disable_help_subcommand(true)
                .args(tree.get_arguments().cloned())
                .subcommand(inner.clone());
            let condition = format!("__fish_afc_using_subcommand {}; and ", inner.get_name());
            let start = "complete -c afc";
            for line in generated(Fish, lower).split(start).skip(1) {
                if line.contains(&format!("{condition}__fish_seen_subcommand_from")) {
                    script.push_str(start);
                    script.push_str(&line.replace(&condition, &format!("{here}; and ")));
                }
            }
        }
    }
    script
}

/// The generator for PowerShell looks for the command in every word, so it has
/// no answer after the name of an archive, and it does not complete values.
/// Both are in the part of the script that this replaces.
fn powershell(tree: Command) -> String {
    let script = generated(PowerShell, tree.clone());
    let mut commands = Vec::new();
    let mut values = String::new();
    powershell_values(&tree, &tree, "afc", &mut commands, &mut values);
    let walk = format!(
        r#"$commands = @({})
    $command = 'afc'
    $previous = ''
    for ($i = 1; $i -lt $commandElements.Count; $i++) {{
        $element = $commandElements[$i].Extent
        if ($element.EndOffset -ge $cursorPosition) {{ break }}
        if ($commands -ccontains "$command;$($element.Text)") {{
            $command = "$command;$($element.Text)"
        }}
        $previous = $element.Text
    }}

    if ($wordToComplete -cmatch '^--[^=]+=') {{
        $previous = $Matches[0]
    }}
    $values = @(switch -CaseSensitive ("$command $previous") {{
{values}    }})
    if ($values.Count -gt 0) {{
        return $values.Where{{ $_ -like "$wordToComplete*" }}.ForEach{{
            [CompletionResult]::new($_, $_, [CompletionResultType]::ParameterValue, $_)
        }}
    }}
"#,
        commands.join(", ")
    );
    let start = script.find("$command = @(").expect("the script has a walk");
    let end = script[start..]
        .find("$completions = ")
        .expect("the walk ends at the list");
    format!("{}{walk}\n    {}", &script[..start], &script[start + end..])
}

/// One line for each option and argument that takes one of a few words, and
/// the name of every command below `command`.
fn powershell_values(
    root: &Command,
    command: &Command,
    path: &str,
    commands: &mut Vec<String>,
    values: &mut String,
) {
    let globals = root
        .get_arguments()
        .filter(|option| option.is_global_set() && path != root.get_name());
    for argument in command.get_arguments().chain(globals) {
        let known: Vec<_> = argument
            .get_possible_values()
            .iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().to_owned())
            .collect();
        if known.is_empty() || !argument.get_action().takes_values() {
            continue;
        }
        let mut before = Vec::new();
        before.extend(argument.get_short().map(|short| format!("-{short}")));
        before.extend(argument.get_long().map(|long| format!("--{long}")));
        if argument.is_positional() {
            before.push(command.get_name().to_owned());
        }
        for mut before in before {
            // Complete the entire word when a value has to follow '='.
            // A word after the bare flag may already be the destination.
            let prefix = if argument.is_require_equals_set() {
                before.push('=');
                before.as_str()
            } else {
                ""
            };
            let words = known
                .iter()
                .map(|name| format!("'{prefix}{name}'"))
                .collect::<Vec<_>>();
            values.push_str(&format!(
                "        '{path} {before}' {{ {}; break }}\n",
                words.join("; ")
            ));
        }
    }
    for child in command.get_subcommands() {
        let path = format!("{path};{}", child.get_name());
        commands.push(format!("'{path}'"));
        powershell_values(root, child, &path, commands, values);
    }
}

/// The tree without its hidden commands and options, which the generators
/// would put into the script.
fn visible(command: &Command) -> Command {
    let mut kept = Command::new(command.get_name().to_owned())
        .disable_help_flag(true)
        .disable_help_subcommand(true)
        .disable_version_flag(true);
    if let Some(about) = command.get_about() {
        kept = kept.about(about.to_string());
    }
    kept = kept.args(
        command
            .get_arguments()
            .filter(|argument| !argument.is_hide_set())
            .map(alone),
    );
    kept.subcommands(
        command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
            .map(visible),
    )
}

/// The argument without its relations to others: one of them may be hidden,
/// and a script has no use for them.
fn alone(argument: &Arg) -> Arg {
    // Zsh shows the name of an argument, so it has the one of the help page.
    let name = value_name(argument).filter(|_| argument.is_positional());
    let mut kept = Arg::new(name.unwrap_or_else(|| argument.get_id().to_string()))
        .action(argument.get_action().clone())
        .value_hint(argument.get_value_hint())
        .global(argument.is_global_set())
        .required(argument.is_required_set());
    if let Some(short) = argument.get_short() {
        kept = kept.short(short);
    }
    if let Some(long) = argument.get_long() {
        kept = kept.long(long.to_owned());
    }
    if let Some(help) = argument.get_help() {
        kept = kept.help(help.to_string());
    }
    if argument.get_action().takes_values() {
        kept = kept
            .value_parser(argument.get_value_parser().clone())
            .require_equals(argument.is_require_equals_set());
        if let Some(names) = argument.get_value_names() {
            kept = kept.value_names(names.to_vec());
        }
        if let Some(count) = argument.get_num_args() {
            kept = kept.num_args(count);
        }
    }
    kept
}
