//! 草稿预览的单飞槽。仅保存最新输入；失效立即发生，网络返回不能撤销回滚或页面卸载。

use super::*;
use hm_contract::ipc::SkinDraftReply;

const EVALUATE: &str = "skin-evaluate-draft";

#[derive(Default)]
pub(super) struct LiveQueue {
    pub wanted: Option<(LiveSig, bool)>,
    pub generation: u64,
    pub running: bool,
    pub mounted: bool,
    pub page: u64,
    pub action: u64,
}

impl LiveQueue {
    pub fn invalidate(&mut self) -> u64 {
        self.generation += 1;
        self.wanted = None;
        self.generation
    }

    pub fn accepts(&self, generation: u64) -> bool {
        self.mounted && self.generation == generation
    }
}

thread_local! {
    static QUEUE: RefCell<LiveQueue> = RefCell::new(LiveQueue::default());
    static CACHED: RefCell<Option<(LiveSig, Arc<SkinDraftReply>)>> = const { RefCell::new(None) };
}

pub(super) fn mount() {
    sto(|s| s.evaluation.set(None));
    QUEUE.with_borrow_mut(|q| {
        q.mounted = true;
        q.page += 1;
        q.invalidate();
    });
    on_cleanup(|| {
        QUEUE.with_borrow_mut(|q| {
            q.mounted = false;
            q.page += 1;
            q.invalidate();
        });
        sto(|s| s.evaluation.set(None));
        PREVIEWING.set(false);
        crate::skin::reapply();
    });
}

pub(super) fn invalidate() -> u64 {
    QUEUE.with_borrow_mut(LiveQueue::invalidate)
}

pub(super) fn accepts(generation: u64) -> bool {
    QUEUE.with_borrow(|q| q.accepts(generation))
}

/// 用户动作独立于自动预览；同输入的设置回流不能取消导入、导出或基底选择。
pub(super) fn begin_action() -> (u64, u64) {
    QUEUE.with_borrow_mut(|q| {
        q.action += 1;
        (q.page, q.action)
    })
}

pub(super) fn action_current(stamp: (u64, u64)) -> bool {
    QUEUE.with_borrow(|q| q.mounted && (q.page, q.action) == stamp)
}

pub(super) fn page() -> u64 {
    QUEUE.with_borrow(|q| q.page)
}

pub(super) fn page_current(page: u64) -> bool {
    QUEUE.with_borrow(|q| q.mounted && q.page == page)
}

pub(super) async fn evaluate(sig: &LiveSig) -> Option<Arc<SkinDraftReply>> {
    if let Some(hit) = CACHED.with_borrow(|cache| {
        cache
            .as_ref()
            .filter(|(s, _)| s == sig)
            .map(|(_, r)| r.clone())
    }) {
        return Some(hit);
    }
    let mut payload = Map::new();
    payload.insert("settings".into(), Value::Object(skin_settings_map(&sig.ss)));
    payload.insert("overlayOpacity".into(), Value::from(sig.opacity));
    payload.insert("prefersLight".into(), Value::from(sig.prefers_light));
    payload.insert(
        "restoreSettings".into(),
        sig.restore
            .as_ref()
            .map_or(Value::Null, |s| Value::Object(skin_settings_map(s))),
    );
    let result =
        bridge::cmd_reply_with(EVALUATE, &payload_args(payload), crate::tree_de::skin_draft).await;
    reply_data(EVALUATE, result).map(Arc::new)
}

fn accept(sig: LiveSig, reply: Arc<SkinDraftReply>, inject: bool) {
    if inject {
        crate::skin::apply_preview(&reply.main);
    }
    set_notes(notes_of(&reply.errors, &reply.live_warnings));
    CACHED.with_borrow_mut(|cache| *cache = Some((sig, reply.clone())));
    sto(|s| s.evaluation.set(Some(reply)));
}

pub(super) fn request(sig: LiveSig, inject: bool) {
    let start = QUEUE.with_borrow_mut(|q| {
        if !q.mounted
            || q.wanted
                .as_ref()
                .is_some_and(|(s, i)| s == &sig && *i == inject)
        {
            return false;
        }
        q.generation += 1;
        q.wanted = Some((sig, inject));
        if q.running {
            false
        } else {
            q.running = true;
            true
        }
    });
    if !start {
        return;
    }
    spawn_local(async {
        loop {
            let next = QUEUE.with_borrow(|q| q.wanted.clone().map(|(s, i)| (q.generation, s, i)));
            let Some((generation, sig, inject)) = next else {
                QUEUE.with_borrow_mut(|q| q.running = false);
                return;
            };
            let reply = evaluate(&sig).await;
            if accepts(generation) {
                if let Some(reply) = reply {
                    accept(sig, reply, inject);
                } else {
                    show_msg(Tone::Err, MsgText::Invalid);
                    QUEUE.with_borrow_mut(|q| q.wanted = None);
                }
            }
            let done = QUEUE.with_borrow_mut(|q| {
                if q.generation == generation || q.wanted.is_none() || !q.mounted {
                    q.running = false;
                    true
                } else {
                    false
                }
            });
            if done {
                return;
            }
        }
    });
}

pub(super) fn cached(sig: &LiveSig) -> Option<Arc<SkinDraftReply>> {
    CACHED.with_borrow(|cache| {
        cache
            .as_ref()
            .filter(|(s, _)| s == sig)
            .map(|(_, r)| r.clone())
    })
}
