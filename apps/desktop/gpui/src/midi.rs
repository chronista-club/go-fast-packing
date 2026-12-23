//! Akai LPD8 MIDI コントローラ連携（Pure Core デコーダ + CoreMIDI ホットプラグ監視）。
//!
//! - **ノブ K1〜K8**: CC 1..=8（LPD8 MK1 既定）および CC 70..=77（LPD8 MK2 既定）を両対応で正規化 `0.0..=1.0` に写像。
//! - **パッド P1〜P8**: Note On 36..=43（velocity > 0）を 0..8 へ写像。
//!   - P1〜P4: 対象部位切替（外壁 / 内壁 / 床 / サッシ）
//!   - P5: 外壁プリセット次へ循環 / P6: 外壁プリセット前へ / P7: 既定へリセット / P8: `GFP/materials.gfp` へ保存

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lpd8Event {
    /// ノブ K1..=K8 (`index: 0..8`, `norm: 0.0..=1.0`)
    Knob { index: u8, norm: f32 },
    /// パッド P1..=P8 (`index: 0..8`)
    Pad { index: u8 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MidiSignal {
    Connected(String),
    Disconnected,
    Event(Lpd8Event),
}

/// MIDI バイト列を `Lpd8Event` へ変換する純関数。
pub fn parse_lpd8_message(bytes: &[u8]) -> Option<Lpd8Event> {
    if bytes.len() < 3 {
        return None;
    }
    let kind = bytes[0] & 0xF0;
    let data1 = bytes[1];
    let data2 = bytes[2];
    match kind {
        // Control Change
        0xB0 => {
            let index = if (1..=8).contains(&data1) {
                data1 - 1
            } else if (70..=77).contains(&data1) {
                data1 - 70
            } else {
                return None;
            };
            Some(Lpd8Event::Knob {
                index,
                norm: (data2 as f32 / 127.0).clamp(0.0, 1.0),
            })
        }
        // Note On (velocity > 0)
        0x90 if data2 > 0 => {
            let index = if (36..=43).contains(&data1) {
                data1 - 36
            } else if (44..=51).contains(&data1) {
                data1 - 44
            } else {
                return None;
            };
            Some(Lpd8Event::Pad { index })
        }
        _ => None,
    }
}

/// バックグラウンドスレッドで LPD8 を自動検出・ホットプラグ接続する。
/// 未接続環境でもエラーにせず静かに待機する。
pub fn spawn_lpd8_listener() -> async_channel::Receiver<MidiSignal> {
    let (tx, rx) = async_channel::unbounded();
    let _ = std::thread::Builder::new()
        .name("gfp-lpd8-midi".into())
        .spawn(move || {
            let mut active_conn: Option<(String, midir::MidiInputConnection<()>)> = None;
            loop {
                if tx.is_closed() {
                    break;
                }
                let Ok(probe) = midir::MidiInput::new("gfp-lpd8-probe") else {
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                };
                let ports = probe.ports();
                let found_name = ports
                    .iter()
                    .filter_map(|p| probe.port_name(p).ok())
                    .find(|n| {
                        let u = n.to_ascii_uppercase();
                        u.contains("LPD8") || u.contains("AKAI")
                    });

                match (&active_conn, found_name) {
                    (Some((cur_name, _)), Some(name)) if *cur_name == name => {
                        // 接続継続中
                    }
                    (Some(_), None) => {
                        active_conn = None;
                        let _ = tx.send_blocking(MidiSignal::Disconnected);
                    }
                    (_, Some(target_name)) => {
                        active_conn = None;
                        if let Ok(midi_in) = midir::MidiInput::new("gfp-lpd8-in")
                            && let Some(port) = midi_in.ports().into_iter().find(|p| {
                                midi_in.port_name(p).ok().as_deref() == Some(&target_name)
                            })
                        {
                            let cb_tx = tx.clone();
                            match midi_in.connect(
                                &port,
                                "gfp-lpd8",
                                move |_stamp, msg, _| {
                                    if let Some(ev) = parse_lpd8_message(msg) {
                                        let _ = cb_tx.try_send(MidiSignal::Event(ev));
                                    }
                                },
                                (),
                            ) {
                                Ok(conn) => {
                                    let _ = tx
                                        .send_blocking(MidiSignal::Connected(target_name.clone()));
                                    active_conn = Some((target_name, conn));
                                }
                                Err(err) => {
                                    tracing::warn!("LPD8 MIDI 接続失敗: {err}");
                                }
                            }
                        }
                    }
                    (None, None) => {}
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lpd8_supports_mk1_mk2_knobs_and_pads() {
        assert_eq!(
            parse_lpd8_message(&[0xB0, 1, 127]),
            Some(Lpd8Event::Knob {
                index: 0,
                norm: 1.0
            })
        );
        assert_eq!(
            parse_lpd8_message(&[0xB0, 77, 0]),
            Some(Lpd8Event::Knob {
                index: 7,
                norm: 0.0
            })
        );
        assert_eq!(
            parse_lpd8_message(&[0x90, 36, 100]),
            Some(Lpd8Event::Pad { index: 0 })
        );
        assert_eq!(
            parse_lpd8_message(&[0x90, 43, 80]),
            Some(Lpd8Event::Pad { index: 7 })
        );
        // velocity 0 は Note Off 相当のため無視
        assert_eq!(parse_lpd8_message(&[0x90, 36, 0]), None);
        assert_eq!(parse_lpd8_message(&[0x80, 36, 64]), None);
    }
}
