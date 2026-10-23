use crate::core::model::DisplayId;

/// How confidently a stored display reference matches a live display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchQuality {
    None,
    Connector,
    InterfacePath,
    Edid,
}

pub fn match_quality(reference: &DisplayId, candidate: &DisplayId) -> MatchQuality {
    if let (Some(vendor), Some(product), Some(serial)) = (
        reference.edid_vendor.as_deref(),
        reference.edid_product.as_deref(),
        reference.edid_serial.as_deref(),
    ) {
        let same = candidate.edid_vendor.as_deref() == Some(vendor)
            && candidate.edid_product.as_deref() == Some(product)
            && candidate.edid_serial.as_deref() == Some(serial);
        if same {
            return MatchQuality::Edid;
        }
    }

    if let (Some(reference_path), Some(candidate_path)) = (
        reference.interface_path.as_deref(),
        candidate.interface_path.as_deref(),
    ) {
        if reference_path == candidate_path {
            return MatchQuality::InterfacePath;
        }
    }

    if reference.connector == candidate.connector {
        return MatchQuality::Connector;
    }

    MatchQuality::None
}

pub fn find_best<'a>(
    reference: &DisplayId,
    candidates: &'a [DisplayId],
) -> Option<(MatchQuality, &'a DisplayId)> {
    candidates
        .iter()
        .map(|candidate| (match_quality(reference, candidate), candidate))
        .filter(|(quality, _)| *quality != MatchQuality::None)
        .max_by_key(|(quality, _)| *quality)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(
        connector: &str,
        vendor: Option<&str>,
        product: Option<&str>,
        serial: Option<&str>,
    ) -> DisplayId {
        DisplayId {
            connector: connector.to_string(),
            edid_vendor: vendor.map(str::to_string),
            edid_product: product.map(str::to_string),
            edid_serial: serial.map(str::to_string),
            interface_path: None,
        }
    }

    #[test]
    fn edid_beats_connector() {
        let reference = display("HDMI-1", Some("DEL"), Some("S2722QC"), Some("59PKLD3"));
        let candidate = display("DP-2", Some("DEL"), Some("S2722QC"), Some("59PKLD3"));
        assert_eq!(match_quality(&reference, &candidate), MatchQuality::Edid);
    }

    #[test]
    fn connector_is_last_resort() {
        let reference = display("HDMI-1", None, None, None);
        let candidate = display("HDMI-1", Some("DEL"), Some("X"), Some("Y"));
        assert_eq!(
            match_quality(&reference, &candidate),
            MatchQuality::Connector
        );
    }

    #[test]
    fn finds_best_candidate() {
        let reference = display("HDMI-1", Some("DEL"), Some("S2722QC"), Some("59PKLD3"));
        let candidates = vec![
            display("HDMI-1", None, None, None),
            display("DP-2", Some("DEL"), Some("S2722QC"), Some("59PKLD3")),
        ];
        let (quality, found) = find_best(&reference, &candidates).expect("match");
        assert_eq!(quality, MatchQuality::Edid);
        assert_eq!(found.connector, "DP-2");
    }
}
