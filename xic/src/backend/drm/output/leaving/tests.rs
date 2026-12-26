use super::*;
use crate::backend::drm::atomic::Pipe;
use crate::backend::drm::choose::Feed;
use crate::backend::drm::uapi::ModeInfo;
use layout::MonitorId;

fn display(connector: u32) -> Plan {
    Plan {
        name: format!("DP-{connector}"),
        id: MonitorId::new("make", "model", ""),
        internal: false,
        mode: ModeInfo::default(),
        usual: ModeInfo::default(),
        modes: Vec::new(),
        feed: Feed {
            connector,
            crtc: 0,
            plane: 1,
        },
        pipe: Pipe {
            connector,
            ..Pipe::default()
        },
        modifiers: Vec::new(),
        cursor_size: None,
        tears: false,
        vrr_capable: false,
        colours: None,
    }
}

fn connectors(plans: &[Plan]) -> Vec<u32> {
    plans.iter().map(|p| p.pipe.connector).collect()
}

#[test]
fn accepts_a_connected_display_we_do_not_show_on_and_rejects_those_we_do() {
    let found = vec![display(1), display(2), display(3)];
    assert_eq!(connectors(&dark(found.clone(), &[1, 3])), [2]);
    assert!(dark(found, &[1, 2, 3]).is_empty());
}
