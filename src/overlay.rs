pub struct OverlayFile {
    pub kpf_path: &'static str,
    pub bytes: &'static [u8],
}

pub static OVERLAY_SCRIPTS: &[OverlayFile] = &[
    OverlayFile {
        kpf_path: "sq_scripts/T1_Compat.nut",
        bytes: include_bytes!("../assets/sq_scripts/T1_Compat.nut"),
    },
];

pub static OVERLAY_META: &[OverlayFile] = &[
    OverlayFile {
        kpf_path: "fm.cfg",
        bytes: include_bytes!("../assets/meta/fm.cfg"),
    },
    OverlayFile {
        kpf_path: "campaigninfo.json",
        bytes: include_bytes!("../assets/meta/campaigninfo.json"),
    },
];
