use std::{fmt::Write as _, io::Write};

use arcforge_core::archive::{
    ArchiveSnapshot, CancellationToken, ExtractionLimits, MetadataAction, escape_display,
    review_conversion,
};

pub(super) use arcforge_core::archive::{ConversionConsent as Consent, ConversionFormat as Format};

use super::{ArchiveOptions, Document, Output, archive_error, stream_json};

pub(super) fn review(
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
    Output { code: 0, text }
}
