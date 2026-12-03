use clap::Parser;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "groupobject",
    version,
    about = "Group text records by selected fields"
)]
struct Args {
    #[arg(
        value_name = "FILE",
        help = "Read UTF-8 records from a file; omit or use - for standard input"
    )]
    file: Option<PathBuf>,

    #[arg(long, value_name = "INDEX", value_delimiter = ',', num_args = 1.., value_parser = parse_field, help = "Select one-based field indices, separated by commas or spaces")]
    fields: Vec<usize>,

    #[arg(long, default_value = "\t", value_name = "TEXT", value_parser = parse_delimiter, help = "Split fields using this literal delimiter (default: a tab)")]
    delimiter: String,

    #[arg(
        long,
        help = "Ignore case when grouping, retaining the first key spelling"
    )]
    ignore_case: bool,

    #[arg(
        long,
        help = "List original records beneath each group, indented by two spaces"
    )]
    members: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Group {
    key: String,
    count: usize,
    members: Vec<String>,
}

fn parse_field(value: &str) -> Result<usize, String> {
    let index = value
        .parse::<usize>()
        .map_err(|_| format!("invalid field index '{value}': expected a positive integer"))?;
    if index == 0 {
        return Err("field indices must start at 1".to_owned());
    }
    Ok(index)
}

fn parse_delimiter(value: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err("delimiter must not be empty".to_owned());
    }
    Ok(value.to_owned())
}

fn group_records(
    reader: impl BufRead,
    fields: &[usize],
    delimiter: &str,
    ignore_case: bool,
    members: bool,
) -> Result<Vec<Group>, String> {
    if delimiter.is_empty() {
        return Err("delimiter must not be empty".to_owned());
    }
    if fields.contains(&0) {
        return Err("field indices must start at 1".to_owned());
    }

    let mut groups: Vec<Group> = Vec::new();
    let mut positions: HashMap<Vec<String>, usize> = HashMap::new();

    for (offset, record) in reader.lines().enumerate() {
        let number = offset + 1;
        let record = record.map_err(|error| format!("could not read record {number}: {error}"))?;
        let key_parts: Vec<&str> = if fields.is_empty() {
            vec![record.as_str()]
        } else {
            let parts: Vec<&str> = record.split(delimiter).collect();
            fields
                .iter()
                .map(|&index| {
                    parts.get(index - 1).copied().ok_or_else(|| {
                        format!(
                            "record {number} is missing selected field {index} (found {})",
                            parts.len()
                        )
                    })
                })
                .collect::<Result<_, _>>()?
        };
        let comparison_key: Vec<String> = key_parts
            .iter()
            .map(|part| {
                if ignore_case {
                    part.to_lowercase()
                } else {
                    (*part).to_owned()
                }
            })
            .collect();

        let position = match positions.get(&comparison_key) {
            Some(&position) => position,
            None => {
                let position = groups.len();
                groups.push(Group {
                    key: key_parts.join(delimiter),
                    count: 0,
                    members: Vec::new(),
                });
                positions.insert(comparison_key, position);
                position
            }
        };
        let group = &mut groups[position];
        group.count += 1;
        if members {
            group.members.push(record);
        }
    }
    Ok(groups)
}

fn write_groups(mut writer: impl Write, groups: &[Group]) -> io::Result<()> {
    for group in groups {
        writeln!(writer, "{}\t{}", group.count, group.key)?;
        for member in &group.members {
            writeln!(writer, "  {member}")?;
        }
    }
    writer.flush()
}

fn run(args: Args) -> Result<(), String> {
    let stdin = io::stdin();
    let reader: Box<dyn BufRead + '_> = match args.file.as_deref() {
        Some(path) if path != Path::new("-") => {
            let file = File::open(path)
                .map_err(|error| format!("could not open '{}': {error}", path.display()))?;
            Box::new(BufReader::new(file))
        }
        _ => Box::new(stdin.lock()),
    };
    let groups = group_records(
        reader,
        &args.fields,
        &args.delimiter,
        args.ignore_case,
        args.members,
    )?;
    let stdout = io::stdout();
    write_groups(io::BufWriter::new(stdout.lock()), &groups)
        .map_err(|error| format!("could not write output: {error}"))
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("groupobject: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_group_and_member_order() {
        let input = b"pear,green\napple,red\npear,yellow\n";
        let groups = group_records(&input[..], &[1], ",", false, true).unwrap();
        let mut output = Vec::new();
        write_groups(&mut output, &groups).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "2\tpear\n  pear,green\n  pear,yellow\n1\tapple\n  apple,red\n"
        );
    }

    #[test]
    fn ignores_case_and_retains_first_spelling() {
        let input = "Éclair::Blue\néCLAIR::blue\n";
        let groups = group_records(input.as_bytes(), &[1, 2], "::", true, false).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, "Éclair::Blue");
        assert_eq!(groups[0].count, 2);
        assert!(groups[0].members.is_empty());
    }

    #[test]
    fn rejects_missing_selected_fields() {
        let input = b"pear,green\napple\n";
        let error = group_records(&input[..], &[2], ",", false, false).unwrap_err();
        assert_eq!(error, "record 2 is missing selected field 2 (found 1)");
    }

    #[test]
    fn handles_complete_lines_empty_records_and_line_endings() {
        let input = b"pear\r\n\r\npear\nlast";
        let groups = group_records(&input[..], &[], "\t", false, false).unwrap();
        let mut output = Vec::new();
        write_groups(&mut output, &groups).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "2\tpear\n1\t\n1\tlast\n"
        );
    }

    #[test]
    fn treats_delimiters_literally_and_preserves_empty_fields() {
        let input = b"pear.*\napple.*\n";
        let groups = group_records(&input[..], &[2], ".*", false, false).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, "");
        assert_eq!(groups[0].count, 2);
    }

    #[test]
    fn rejects_invalid_options_and_invalid_utf8() {
        assert!(parse_field("0").is_err());
        assert!(parse_field("-1").is_err());
        assert!(parse_field("text").is_err());
        assert!(parse_delimiter("").is_err());
        assert!(group_records(&b"\xff\n"[..], &[], ",", false, false).is_err());
    }
}
