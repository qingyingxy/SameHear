//! An explicit, editable set of application trees. Never use endpoint loopback
//! as a fallback: it would also contain the remote voice and system alerts.
use super::{application::AppCapture, catalog, native::OwnedHandle};
use crate::{mixer::Stream, Application, Mixer, Status, Track, BLOCK};
use anyhow::{ensure, Context, Result};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

const LIMIT: usize = 12;
const STEP: Duration = Duration::from_millis(10);

#[derive(Default)]
struct Tree {
    parents: HashMap<u32, u32>,
    blocked: HashSet<u32>,
}

impl Tree {
    fn snapshot() -> Result<Self> {
        let mut tree = Self::default();
        unsafe {
            let list = OwnedHandle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
            let mut row = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(list.0, &mut row)?;
            loop {
                tree.parents
                    .insert(row.th32ProcessID, row.th32ParentProcessID);
                let len = row
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(row.szExeFile.len());
                let file = String::from_utf16_lossy(&row.szExeFile[..len]).to_ascii_lowercase();
                let name = file.trim_end_matches(".exe");
                if catalog::communication(name) || name == "samehear" {
                    tree.blocked.insert(row.th32ProcessID);
                }
                if let Err(err) = Process32NextW(list.0, &mut row) {
                    if err.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
                        return Err(err.into());
                    }
                    break;
                }
            }
        }
        Ok(tree)
    }

    fn contains(&self, root: u32, mut pid: u32) -> bool {
        // Windows may retain an exited parent's PID. Do not loop on stale edges.
        for _ in 0..=self.parents.len() {
            if pid == root {
                return true;
            }
            let Some(&parent) = self.parents.get(&pid) else {
                return false;
            };
            if parent == 0 || parent == pid {
                return false;
            }
            pid = parent;
        }
        false
    }

    fn validate(&self, ids: &[u32]) -> Result<()> {
        for (idx, &root) in ids.iter().enumerate() {
            ensure!(
                self.parents.contains_key(&root),
                "所选程序已退出，请刷新后重新选择"
            );
            ensure!(
                !self
                    .blocked
                    .iter()
                    .any(|&chat| self.contains(root, chat) || self.contains(chat, root)),
                "列表里有通话程序或它的子进程，请只选独立播放器"
            );
            ensure!(
                !ids[..idx]
                    .iter()
                    .any(|&other| self.contains(root, other) || self.contains(other, root)),
                "所选应用包含重复的父子进程，请只保留一个"
            );
        }
        Ok(())
    }
}

struct Member {
    app: Application,
    capture: AppCapture,
    track: Stream,
    setting: Track,
}

impl Member {
    fn read(&mut self) -> Result<()> {
        let audible = self.setting.gain() > 0.;
        self.capture.read(|frame| {
            if audible {
                self.track.push(frame);
            }
        })
    }

    fn change(&mut self, next: &Track) -> bool {
        let previous = self.setting.gain();
        self.track.member_gain(next.gain());
        self.setting = next.clone();
        previous > 0. && next.gain() == 0.
    }
}

pub(super) struct Group {
    members: Vec<Member>,
    clock: Instant,
    pub gaps: u64,
    pub dropped: u64,
}

impl Group {
    pub fn new(settings: &[Track]) -> Result<Self> {
        let mut group = Self {
            members: Vec::new(),
            clock: Instant::now(),
            gaps: 0,
            dropped: 0,
        };
        group.update(settings)?;
        Ok(group)
    }

    // Resolve every PID + creation time and validate the combined tree before
    // changing a running group. Keep the live capture workers of retained IDs.
    pub fn update(&mut self, settings: &[Track]) -> Result<bool> {
        validate_settings(settings)?;
        let mut approved = Vec::with_capacity(settings.len());
        for setting in settings {
            let (process, app) = catalog::lookup_app(&setting.id)?;
            ensure!(!app.browser, "浏览器可能包含网页通话，请使用单应用模式");
            approved.push((process, app));
        }
        let roots: Vec<_> = approved.iter().map(|(process, _)| process.pid).collect();
        Tree::snapshot()
            .context("无法核对通话进程")?
            .validate(&roots)?;
        let mut additions = Vec::new();
        for ((process, app), setting) in approved.into_iter().zip(settings) {
            if self.members.iter().any(|m| m.app.id == setting.id) {
                continue;
            }
            additions.push(Member {
                app,
                capture: AppCapture::new(process)?,
                track: Stream::player(setting.gain()),
                setting: setting.clone(),
            });
        }
        Ok(self.commit(settings, additions))
    }

    fn commit(&mut self, settings: &[Track], additions: Vec<Member>) -> bool {
        let mut flush = false;
        self.members.retain_mut(|m| {
            if let Some(next) = settings.iter().find(|s| s.id == m.app.id) {
                flush |= m.change(next);
                true
            } else {
                flush = true;
                false
            }
        });
        self.members.extend(additions);
        flush
    }

    pub fn set_track(&mut self, setting: &Track) -> Result<bool> {
        ensure!(setting.volume <= 100, "音量必须在 0% 到 100% 之间");
        let member = self
            .members
            .iter_mut()
            .find(|m| m.app.id == setting.id)
            .context("这个应用已退出，请刷新列表")?;
        Ok(member.change(setting))
    }

    pub fn describe(&self, status: &mut Status) {
        status.members = self.members.iter().map(|m| m.app.clone()).collect();
        status.tracks = self.members.iter().map(|m| m.setting.clone()).collect();
        status.app = Some(Application {
            id: "group".into(),
            pid: 0,
            active: true,
            browser: false,
            player: false,
            name: format!("多应用 · {} 个", self.members.len()),
        });
    }

    pub fn underruns(&self) -> u64 {
        self.members.iter().map(|m| m.track.underruns).sum()
    }

    pub fn pump(&mut self, mixer: &mut Mixer, status: &mut Status) -> Result<()> {
        let before = self.members.len();
        let mut lost = None;
        // A process can exit between checking its handle and reading the
        // queue. Retire that member alone in either case.
        let mut failure = None;
        self.members.retain_mut(|m| {
            if !m.capture.alive() {
                lost = Some(m.app.name.clone());
                return false;
            }
            if let Err(err) = m.read() {
                if !m.capture.alive() {
                    lost = Some(m.app.name.clone());
                    return false;
                }
                failure = Some(err.context(format!("无法连接 {}", m.app.name)));
                return false;
            }
            true
        });
        if self.members.is_empty() {
            return Err(failure.unwrap_or_else(|| anyhow::anyhow!("选中的所有应用均已关闭")));
        }
        if before != self.members.len() {
            mixer.clear_app();
            self.describe(status);
            status.error = failure
                .map(|err| format!("{err:#}。其余应用继续分享。"))
                .or_else(|| lost.map(|name| format!("{name} 已退出，其余应用继续分享。")));
        }
        self.gaps = 0;
        self.dropped = 0;
        let mut ready = 0;
        for member in &mut self.members {
            self.gaps += member.capture.gaps;
            ready += usize::from(member.capture.ready);
            self.dropped += member.track.dropped + member.capture.dropped;
        }
        status.connecting = ready == 0;
        let now = Instant::now();
        if now.duration_since(self.clock) > STEP * 10 {
            self.clock = now - STEP;
        }
        while now.duration_since(self.clock) >= STEP {
            let mut block = [[0.; 2]; BLOCK];
            for member in &mut self.members {
                member.track.add_to(&mut block);
            }
            for frame in block {
                mixer.push_app(frame);
            }
            self.clock += STEP;
        }
        Ok(())
    }
}

fn validate_settings(settings: &[Track]) -> Result<()> {
    ensure!(
        (1..=LIMIT).contains(&settings.len()),
        "请选择 1 到 12 个应用"
    );
    let mut ids = HashSet::new();
    for item in settings {
        ensure!(
            item.volume <= 100 && !item.id.is_empty() && ids.insert(&item.id),
            "音轨重复或音量无效，请重新选择"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Engine;
    use crate::Action;

    fn member(id: &str, level: f32) -> Member {
        Member {
            app: catalog::Process::synthetic(id).application(true).unwrap(),
            capture: AppCapture::synthetic(id, level),
            setting: Track {
                id: id.into(),
                volume: 100,
                muted: false,
            },
            track: Stream::player(1.),
        }
    }

    #[test]
    fn group_keeps_the_remaining_track_and_voice_after_edit_exit_and_stop() {
        let mut e = Engine::default();
        let a = member("a", 0.30);
        let b = member("b", 0.12);
        let c = member("c", 0.24);
        let after = [b.setting.clone(), c.setting.clone()];
        let mut group = Group {
            members: vec![a, b],
            clock: Instant::now(),
            dropped: 0,
            gaps: 0,
        };
        assert!(group.commit(&after, vec![c]));
        group.describe(&mut e.status);
        e.group = Some(group);
        e.bump_revision();
        let revision = e.status.revision;
        e.status.mic = Some("voice".into());
        e.status.cable = Some("pair".into());
        let mute = || Action::SetTrack {
            revision,
            ticket: None,
            track: Track {
                id: "c".into(),
                volume: 70,
                muted: true,
            },
        };
        e.apply(mute()).unwrap();
        assert_eq!(e.status.tracks[1].gain(), 0.);
        e.group.as_mut().unwrap().clock -= STEP * 2;
        e.pump_app().unwrap();
        e.group.as_ref().unwrap().members[1].capture.signal_exit();
        e.group.as_mut().unwrap().clock -= STEP * 3;
        e.pump_app().unwrap();
        assert_eq!(e.status.tracks, after[..1]);
        assert!(e.status.error.as_deref().unwrap().contains("c 已退出"));
        assert_ne!(revision, e.status.revision);
        assert!(e.apply(mute()).is_err());
        let mut out = [[0.; 2]; BLOCK];
        let levels = e.mixer.render(&mut out);
        assert!(levels.app > 0., "retained track lost its buffered audio");
        e.apply(Action::Unshare).unwrap();
        assert_eq!(e.status.mic.as_deref(), Some("voice"));
        assert_eq!(e.status.cable.as_deref(), Some("pair"));
        assert!(!e.status.sharing() && e.status.tracks.is_empty());
        assert!(e.apply(mute()).is_err());
        e.apply(Action::Stop).unwrap();
        assert!(!e.status.active());
        assert!(e.status.cable.is_none());
    }

    #[test]
    fn track_settings_reject_ambiguous_or_invalid_edits() {
        let a = Track {
            id: "a".into(),
            volume: 75,
            muted: false,
        };
        let b = Track {
            id: "b".into(),
            volume: 80,
            muted: true,
        };
        assert_eq!(a.gain(), 0.75);
        assert_eq!(b.gain(), 0.);
        assert!(validate_settings(&[a.clone(), b]).is_ok());
        assert!(validate_settings(&[]).is_err());
        assert!(validate_settings(&[a.clone(), a.clone()]).is_err());
        assert!(validate_settings(&[Track { volume: 101, ..a }]).is_err());
    }
    #[test]
    fn exclude_chat_relatives_duplicates_and_overlapping_trees() {
        let tree = Tree {
            parents: HashMap::from([(1, 0), (2, 1), (3, 2), (4, 3), (5, 1), (6, 5), (7, 1)]),
            blocked: HashSet::from([3]),
        };
        assert!(tree.validate(&[5, 7]).is_ok());
        for selection in [
            vec![3],
            vec![2],
            vec![4],
            vec![6, 5],
            vec![5, 6],
            vec![7, 7],
            vec![0],
        ] {
            assert!(tree.validate(&selection).is_err());
        }
        for app in ["qq", "weixin", "discord", "oopz", "kook", "voicemeeter"] {
            assert!(catalog::communication(app));
        }
        assert!(!catalog::communication("qqmusic"));
    }
}
