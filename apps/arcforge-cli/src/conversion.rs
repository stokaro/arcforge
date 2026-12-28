use std::{fmt::Write as _, io::Write};

use arcforge_core::archive::{
    ArchiveSnapshot, CancellationToken, ConversionOptions, ConversionProgress, ExtractionLimits,
    MetadataAction, WorkPhase, WorkProgress, convert_archive, escape_display, review_conversion,
};

pub(super) use arcforge_core::archive::ConversionConsent as Consent;

use super::options::ArchiveOptions;
use super::work_progress::WorkLine;
use super::{
    Document, Output, archive_error, changed_name_line, create, relative_line, stream_json,
    stream_output, warning_lines,
};

pub(super) fn opens_encrypted_payload(
    operation: arcforge_core::ArchiveOperation,
    options: &ArchiveOptions,
) -> bool {
    operation == arcforge_core::ArchiveOperation::Convert
        && !options.dry_run
        && options
            .conversion
            .is_some_and(|(_, consent)| consent.allow_encryption_loss)
}

pub(super) fn run(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
    stdout: &mut dyn Write,
) -> Output {
    let (format, consent) = options
        .conversion
        .expect("validated conversion review options");
    let destination = options
        .output
        .as_deref()
        .expect("validated conversion destination");
    let limits = ExtractionLimits {
        stream: options.remaining.bound(options.stream_limits.clone()),
        ..ExtractionLimits::default()
    };
    if !options.dry_run {
        let line = WorkLine::new("Converting the archive");
        let result = convert_archive(
            snapshot,
            destination,
            ConversionOptions { format, consent },
            &limits,
            cancel,
            &mut |at| match at {
                ConversionProgress::Decoding {
                    done,
                    total,
                    sample,
                } => {
                    line.sink().report(WorkProgress::step(
                        WorkPhase::Entries,
                        done,
                        total,
                        sample
                            .total_bytes_written
                            .saturating_add(sample.bytes_discarded),
                    ));
                }
                ConversionProgress::Creating(sample) => {
                    super::create::report_creation(line.sink(), sample);
                }
                ConversionProgress::Publishing => {}
            },
        );
        line.clear();
        let report = match result {
            Ok(report) => report,
            Err(error) => return archive_error(error, options.json),
        };
        // As for a new archive that misses something.
        let code = create::exit_code(report.review.left_out.is_empty());
        if options.json {
            let output = stream_json(&Document::new("conversion", report), stdout);
            return Output {
                code: if output.code == 0 { code } else { output.code },
                ..output
            };
        }
        let written = report.written;
        let links = match written.links {
            0 => String::new(),
            links => format!(", {links} links"),
        };
        let mut text = format!(
            "Created {} with {} files{links} and {} folders. The source archive is unchanged.\n{}{}",
            escape_display(&written.destination),
            written.files,
            written.folders,
            warning_lines(&report.link_warnings),
            warning_lines(&written.post_commit_warnings),
        );
        text.extend(report.review.changed_names.iter().map(changed_name_line));
        text.push_str(&relative_line(report.review.relative_paths, "new archive"));
        let left_out = &report.review.left_out;
        text.push_str(&create::left_out_lines(left_out.iter(), std::iter::empty()));
        text.push_str(&create::missing_line(
            left_out.len(),
            "The archive was created",
        ));
        return Output { code, text };
    }
    let review = match review_conversion(snapshot, destination, format, consent, &limits, cancel) {
        Ok(review) => review,
        Err(error) => return archive_error(error, options.json),
    };
    if options.json {
        return stream_json(&Document::new("conversion_review", review), stdout);
    }
    let size = review.total_bytes.map_or_else(
        || "decoded size unknown".into(),
        |bytes| format!("{bytes} bytes"),
    );
    let mut text = format!(
        "Convert {} ({}) to {} ({})\n{}\n{} entries, {size}\n",
        review.source.format,
        review.source.provider,
        review.destination.format,
        review.destination.provider,
        escape_display(&review.destination.path),
        review.entries.len(),
    );
    for effect in review.effects {
        let action = match effect.action {
            MetadataAction::Preserve => "Preserve",
            MetadataAction::Transform => "Transform",
            MetadataAction::Drop => "Drop",
            MetadataAction::Unsupported => "Unsupported",
        };
        let _ = writeln!(text, "  {action} · {}", effect.description);
    }
    text.extend(review.changed_names.iter().map(changed_name_line));
    text.push_str(&relative_line(review.relative_paths, "new archive"));
    text.push_str(&create::left_out_lines(
        review.left_out.iter(),
        std::iter::empty(),
    ));
    for feature in review.blocked_by {
        use arcforge_core::archive::ConversionFeature;
        let message = match feature {
            ConversionFeature::Comments => "Comment loss requires --allow-comment-loss.",
            ConversionFeature::Encryption => {
                "Removing encryption requires --allow-encryption-loss."
            }
            _ => "This feature needs additional consent.",
        };
        let _ = writeln!(text, "{message}");
    }
    stream_output(stdout, |writer| {
        writer.write_all(text.as_bytes())?;
        for entry in review.entries {
            writeln!(
                writer,
                "  [{}] {}",
                entry.entry_id,
                escape_display(&entry.path)
            )?;
        }
        Ok(())
    })
}
