//! A completed quest's reward in co-op: when the host
//! completes a quest, each guest gets that quest's XP and caps.
//!
//! A quest's reward is not data: it is what the scripts that finish it give the player
//! [observed: FalloutNV.esm's completing stage result scripts and the dialogue result
//! scripts that set them call `RewardXP` and `Player.AddItem Caps001`]. So the host's
//! game keeps a [`RewardLedger`] of what its scripts gave the player (XP from `RewardXP`,
//! caps added to the player) and gives the gains around a completion to that quest: the
//! ones of the last [`BEFORE`] frames (a dialogue result script that pays before it sets
//! the completing stage), and the ones of the next [`AFTER`] frames (a quest script that
//! pays on its next run) [design]. Gains a result script of a quest gives (its stages',
//! its dialogue lines') are that quest's and wait for its completion however long it
//! takes: Sunny Smiles pays Back in the Saddle's caps in the end script of a VCG02 line
//! and the quest completes some seconds later, after the next lines [observed: buckallobill, in game, FNV 1.4.0.525; caps paid 5 s before VCG02 completed; FalloutNV.esm INFO 0x0010B3DA's
//! end script `Player.AddItem Caps001 50`] [design]. The engine takes the rewards that are due
//! ([`RewardLedger::due`]) and sends them to the guests, which take them with
//! [`Game::take_coop_reward`]. Item rewards stay the host's: they are for a later
//! "synced progression" option [design].
//!
//! **Script XP outside a completion** goes to the guests at once (#8656) [design]: with
//! [`RewardLedger::send_loose_now`] on (the default when no guest sits out a questline),
//! every XP gain outside an open completion — both loose gains outside any result script
//! and gains held for a paying quest (Deputy Beagle's rescue line INFO 0x000E501C) — is
//! emitted immediately by [`RewardLedger::due`] as a [`QuestReward`] of [`SCRIPT_XP`],
//! recording how much XP was already sent so a later completion claiming those gains
//! excludes it (paying only unsent XP and all caps) and expired gains are never sent
//! twice. With [`RewardLedger::send_loose_now`] off, held XP waits up to [`WAIT`] frames
//! for its quest to complete and loose XP waits [`BEFORE`] frames before going out as
//! [`SCRIPT_XP`]. Caps always wait for a completion (a script's caps may be a sale), and
//! challenges' reward scripts are the host's own (not recorded,
//! `functions::player::reward_xp`).
//!
//! **Hand-outs** are not rewards: the items a quest's or a dialogue line's result script
//! gives the player along the way (Sunny Smiles' varmint rifle and its rounds, Ringo's
//! Caravan deck) go to every player [design]. The ledger keeps
//! them ([`RewardLedger::hand_out`], not caps), unless the same script took caps from the
//! player (a purchase); each run of a result script is one batch, which names the quest
//! (and stage) whose script gave it ([`Gift`]). Quest items are hand-outs too [design: a
//! guest on a fresh save gets every item the host's quests hand out]. A guest takes them with
//! [`Game::take_coop_gift`]:
//! - nothing of a batch whose quest its own game has completed, or whose stage its own
//!   game has done (a guest whose save finished the story gets none of
//!   the items it already received there, and nothing stacks twice) [design];
//! - otherwise ammo, aid and chips always (a gun's rounds come with the gun);
//! - Caravan cards only if it had none when the batch began (one deck), into its Caravan
//!   cards as AddCardToPlayer puts them, not its inventory (the card's own script takes the
//!   card away on the host [observed: buckallobill, in game, FNV 1.4.0.525]; a guest's deck builder listed none [design]);
//! - anything else, quest items included, only if it has none of it yet (no second rifle,
//!   no second key).
//!
//! A quest's own script (its GameMode and other blocks) and an object's script that
//! names a quest hand out too (a fresh guest gets every
//! quest item, also those a quest's script gives) [design]: [`RewardLedger::open_script`]
//! around each such run outside a result script. The quest is the script's own, or the
//! first quest the object's script names in its reference list (Dead Money's Tampico
//! script SCPT 0x0100FFD4 names NVDLC01MQ03b, Honest Hearts' SCPT 0x0200F703 names
//! NVDLC02MQ02c) [observed: the data], else the quest whose stage or objective the run
//! sets; the stage is that quest's stage then (or the stage the run sets). An object's
//! script that names no quest and moves none (a pickup, a vendor) hands out nothing,
//! and a run that takes anything from the player (an exchange such as Old World Blues'
//! or Lonesome Road's book and junk chutes, a purchase) keeps its items the host's.

use crate::game::Game;
use fnv_sim::FormId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Gains this many frames before a completion are its reward (about half a second).
pub const BEFORE: u64 = 30;
/// Gains this many frames after a completion are its reward too (about a second); the
/// reward is due then.
pub const AFTER: u64 = 60;

/// XP a quest's result script gave waits this many frames (about 15 s) for that quest to
/// complete before it goes to the guests as script XP [design: Sunny Smiles' caps came
/// 5 s before VCG02 completed].
pub const WAIT: u64 = 900;

/// The "quest" of script XP no completion claimed (module notes).
pub const SCRIPT_XP: FormId = FormId(0);

/// Gains held for quests to complete kept at most (the oldest go first).
const HELD_MAX: usize = 256;

/// The caps item (main's `caravan::CAPS`).
pub use crate::caravan::CAPS;

/// Whether a guest whose own game completed a quest takes that quest's completion XP and
/// caps again when the host completes it. On: every guest takes XP and caps, finished
/// or not; only items keep the no-repeat rule [design].
pub const REPEAT_DONE_REWARDS: bool = true;

/// One item of a hand-out batch (module notes): what the host's result script gave the
/// player, and the quest and stage that script belongs to (`stage` `None`: a dialogue
/// line's script, or a script of the quest's own run).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gift {
    pub batch: u32,
    pub item: FormId,
    pub count: i32,
    pub quest: Option<FormId>,
    pub stage: Option<i32>,
}

/// A completed quest's XP and caps, for the guests.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestReward {
    pub quest: FormId,
    /// XP as `RewardXP` was given it (before the host's perks changed it).
    pub xp: f64,
    pub caps: i32,
}

impl QuestReward {
    /// Nothing to give.
    pub fn is_empty(&self) -> bool {
        self.xp <= 0.0 && self.caps <= 0
    }
}

/// The part of a completed quest's reward already known before its [`AFTER`] window
/// closes, yielded once per completion by [`RewardLedger::early`] for immediate
/// best-effort delivery on the optional `RewardEarly` lane (#8652).
#[derive(Debug, Clone, PartialEq)]
pub struct EarlyReward {
    pub quest: FormId,
    pub stage: i32,
    /// XP as `RewardXP` was given it (before the host's perks changed it).
    pub xp: f64,
    pub caps: i32,
}

/// A completed quest whose reward window is still open inside [`RewardLedger`].
#[derive(Debug, Clone)]
struct OpenReward {
    reward: QuestReward,
    stage: i32,
    until: u64,
    early_sent: bool,
}

/// A gain outside any result script, waiting in [`RewardLedger::recent`] for a nearby
/// completion to claim it.
#[derive(Debug, Clone)]
struct RecentGain {
    frame: u64,
    xp: f64,
    /// XP from this gain already emitted early as [`SCRIPT_XP`] (#8656).
    xp_sent: f64,
    caps: i32,
}

/// A gain from a quest's result script, waiting in [`RewardLedger::held`] for that quest
/// to complete.
#[derive(Debug, Clone)]
struct HeldGain {
    frame: u64,
    quest: FormId,
    xp: f64,
    /// XP from this gain already emitted early as [`SCRIPT_XP`] (#8656).
    xp_sent: f64,
    caps: i32,
}

/// What the host's scripts gave its player, and the quests they were for (module notes).
/// Off ([`RewardLedger::on`] false) it keeps nothing: only a co-op host turns it on.
#[derive(Debug, Clone)]
pub struct RewardLedger {
    pub on: bool,
    /// Whether unsent XP outside an open completion (loose `recent` gains and `held`
    /// result-script gains) is paid to guests at once as [`SCRIPT_XP`] instead of waiting
    /// [`BEFORE`] / [`WAIT`] frames (#8656). Caps still wait for a completion.
    pub send_loose_now: bool,
    /// Gains no completion has claimed.
    recent: VecDeque<RecentGain>,
    /// Completed quests whose reward is still growing, with the frame it is due.
    open: Vec<OpenReward>,
    /// The quest whose result script runs now ([`RewardLedger::paying`]).
    paying: Option<FormId>,
    /// Gains a quest's result scripts gave, waiting for that quest's completion.
    held: Vec<HeldGain>,
    /// Hand-outs of the result script running now: (item, count, quest, stage), the quest
    /// and stage whose script gave it (a stage's script may set another quest's stage).
    giving: Vec<(FormId, i32, Option<FormId>, Option<i32>)>,
    /// The quest stage whose result script runs now (`Game::set_stage`): (quest, stage).
    pub stage: Option<(FormId, i32)>,
    /// Hand-outs ready for the guests.
    pub gifts: Vec<Gift>,
    /// Quests that ended in the host's game, in the order they did: completed (`false`)
    /// or failed (`true`, a Fail Quest stage or FailQuest), for the guests' quest lines
    /// and lists. Each goes at once, apart from the completion's reward, which
    /// waits for its window ([`RewardLedger::due`]) and is left out when it gives nothing:
    /// a quest that pays nothing and fails a second after it completes (VMS39
    /// [observed: buckallobill, in game, FNV 1.4.0.525]) showed neither line on the guest when the line rode the reward [design: a found bug].
    pub ended: Vec<(FormId, bool)>,
    batch: u32,
    /// The quest or object script running now outside any result script
    /// ([`RewardLedger::open_script`]).
    scripted: Option<ScriptRun>,
}

impl Default for RewardLedger {
    fn default() -> Self {
        Self {
            on: false,
            send_loose_now: true,
            recent: VecDeque::new(),
            open: Vec::new(),
            paying: None,
            held: Vec::new(),
            giving: Vec::new(),
            stage: None,
            gifts: Vec::new(),
            ended: Vec::new(),
            batch: 0,
            scripted: None,
        }
    }
}

/// A quest's or an object's script run (a GameMode or event block), for its hand-outs
/// (module notes).
#[derive(Debug, Clone, Default)]
struct ScriptRun {
    /// The quest it is for, and that quest's stage then.
    quest: Option<(FormId, Option<i32>)>,
    /// It took something from the player (an exchange, a purchase).
    took: bool,
    giving: Vec<(FormId, i32)>,
}

impl RewardLedger {
    /// The scripts gave the player `xp` and `caps` in `frame`: to the newest quest still
    /// taking its reward, else kept for a completion to come.
    pub fn gain(&mut self, frame: u64, xp: f64, caps: i32) {
        if !self.on || (xp <= 0.0 && caps <= 0) {
            return;
        }
        let (xp, caps) = (xp.max(0.0), caps.max(0));
        if let Some(o) = self.open.last_mut() {
            o.reward.xp += xp;
            o.reward.caps += caps;
            return;
        }
        if let Some(q) = self.paying {
            self.held.push(HeldGain { frame, quest: q, xp, xp_sent: 0.0, caps });
            // Pay of quests that never complete (the freeform ones) is not kept for ever.
            if self.held.len() > HELD_MAX {
                self.held.remove(0);
            }
            return;
        }
        self.recent.push_back(RecentGain { frame, xp, xp_sent: 0.0, caps });
    }

    /// A result script gave the player `count` of `item` (not caps).
    pub fn hand_out(&mut self, item: FormId, count: i32) {
        if self.on && self.paying.is_none() && count > 0 {
            if let Some(r) = self.scripted.as_mut() {
                r.giving.push((item, count));
            }
            return;
        }
        if self.on && self.paying.is_some() && count > 0 {
            // A stage's script may say another quest's line: that line's hand-outs name
            // no stage.
            let stage = self.stage.filter(|(q, _)| Some(*q) == self.paying).map(|(_, s)| s);
            self.giving.push((item, count, self.paying, stage));
        }
    }

    /// The result script that ran ended: its hand-outs become one batch for the guests,
    /// unless it took caps from the player (`bought`: a purchase is the buyer's).
    pub fn handed_out(&mut self, bought: bool) -> usize {
        if self.giving.is_empty() {
            return 0;
        }
        let given = std::mem::take(&mut self.giving);
        if bought {
            return 0;
        }
        self.batch = self.batch.wrapping_add(1);
        let n = given.len();
        let batch = self.batch;
        self.gifts.extend(given.into_iter().map(|(item, count, quest, stage)| Gift { batch, item, count, quest, stage }));
        n
    }

    /// A quest's or an object's script starts running outside any result script, for
    /// `quest` (the quest whose script it is, or the quest an object's script names;
    /// `None`: none yet) at that quest's `stage`. Whether this call opened the run (a run
    /// already open, or a result script running, keeps its own); [`Self::close_script`]
    /// ends what it opened.
    pub fn open_script(&mut self, quest: Option<(FormId, Option<i32>)>) -> bool {
        if !self.on || self.paying.is_some() || self.scripted.is_some() {
            return false;
        }
        self.scripted = Some(ScriptRun { quest, ..ScriptRun::default() });
        true
    }

    /// A quest's stage was set (`Some`) or its objective changed while a script ran: an
    /// object's script that named no quest is for this one, and a stage set of its own
    /// quest is the stage its hand-outs name.
    pub fn quest_moved(&mut self, quest: FormId, stage: Option<i32>) {
        let Some(r) = self.scripted.as_mut() else { return };
        match &mut r.quest {
            None => r.quest = Some((quest, stage)),
            Some((q, s)) if *q == quest && stage.is_some() => *s = stage,
            _ => {}
        }
    }

    /// The player lost an item while a script ran: that run's hand-outs were an exchange
    /// (or a purchase) and stay the host's.
    pub fn took_from_player(&mut self) {
        if let Some(r) = self.scripted.as_mut() {
            r.took = true;
        }
    }

    /// The script run [`Self::open_script`] opened ended: its hand-outs become one batch
    /// for the guests if it is for a quest and took nothing from the player. The count.
    pub fn close_script(&mut self) -> usize {
        let Some(r) = self.scripted.take() else { return 0 };
        let Some((quest, stage)) = r.quest.filter(|_| !r.took && !r.giving.is_empty()) else { return 0 };
        self.batch = self.batch.wrapping_add(1);
        let batch = self.batch;
        let n = r.giving.len();
        self.gifts.extend(r.giving.into_iter().map(|(item, count)| Gift { batch, item, count, quest: Some(quest), stage }));
        n
    }

    /// A result script of `quest` starts running (`Some`), or the one that ran before it
    /// is back (what this returned): its gains are held for `quest`'s completion.
    pub fn paying(&mut self, quest: Option<FormId>) -> Option<FormId> {
        std::mem::replace(&mut self.paying, quest)
    }

    /// `quest` was completed in `frame`: it takes what was held for it, the gains of the
    /// last [`BEFORE`] frames (held for another quest or not: a result script may pay,
    /// move one quest on and complete another), and those of the next [`AFTER`].
    pub fn completed(&mut self, frame: u64, quest: FormId) {
        self.completed_at(frame, quest, 0);
    }

    /// [`Self::completed`], recording the host quest's `stage` at completion for
    /// [`Self::early`].
    pub fn completed_at(&mut self, frame: u64, quest: FormId, stage: i32) {
        if !self.on {
            return;
        }
        self.ended.push((quest, false));
        let mut r = QuestReward { quest, xp: 0.0, caps: 0 };
        self.held.retain(|h| {
            let mine = h.quest == quest || h.frame.saturating_add(BEFORE) >= frame;
            if mine {
                r.xp += (h.xp - h.xp_sent).max(0.0);
                r.caps += h.caps;
            }
            !mine
        });
        // Older gains stay: their unsent XP goes as script XP (`due`).
        self.recent.retain(|g| {
            let mine = g.frame.saturating_add(BEFORE) >= frame;
            if mine {
                r.xp += (g.xp - g.xp_sent).max(0.0);
                r.caps += g.caps;
            }
            !mine
        });
        self.open.push(OpenReward { reward: r, stage, until: frame + AFTER, early_sent: false });
    }

    /// The part of each open completion's reward already known at `frame` (before its
    /// [`AFTER`] window closes), yielded once per completion for immediate delivery on the
    /// optional `RewardEarly` lane (#8652). Completions that have not yet paid any whole
    /// XP or caps wait so a script paying on a later frame still goes early; completions
    /// whose window has already closed (`until <= frame`) are left for [`Self::due`].
    pub fn early(&mut self, frame: u64) -> Vec<EarlyReward> {
        let mut out = Vec::new();
        for o in &mut self.open {
            if !o.early_sent && frame < o.until && o.reward.quest != SCRIPT_XP && (o.reward.xp >= 1.0 || o.reward.caps > 0) {
                o.early_sent = true;
                out.push(EarlyReward { quest: o.reward.quest, stage: o.stage, xp: o.reward.xp, caps: o.reward.caps });
            }
        }
        out
    }

    /// The rewards due by `frame` (their window closed), in the order the quests were
    /// completed; ones with nothing to give are left out.
    ///
    /// With [`Self::send_loose_now`] on, unsent XP in `recent` and `held` is yielded at
    /// once as [`SCRIPT_XP`] (and marked sent so a later completion or expiry excludes it);
    /// caps still wait for a completion. With [`Self::send_loose_now`] off, loose XP waits
    /// [`BEFORE`] frames and held XP waits [`WAIT`] frames.
    pub fn due(&mut self, frame: u64) -> Vec<QuestReward> {
        let mut out = Vec::new();
        // Script XP no completion can claim any more (or all unsent script XP at once when
        // `send_loose_now` is on) goes on its own (module notes); such caps are the host's.
        let mut loose = 0.0;
        while self.recent.front().is_some_and(|g| g.frame.saturating_add(BEFORE) < frame) {
            if let Some(g) = self.recent.pop_front() {
                loose += (g.xp - g.xp_sent).max(0.0);
            }
        }
        if self.send_loose_now {
            for g in &mut self.recent {
                let unsent = (g.xp - g.xp_sent).max(0.0);
                if unsent > 0.0 {
                    loose += unsent;
                    g.xp_sent = g.xp;
                }
            }
        }
        for h in &mut self.held {
            if self.send_loose_now || h.frame.saturating_add(WAIT) < frame {
                let unsent = (h.xp - h.xp_sent).max(0.0);
                if unsent > 0.0 {
                    loose += unsent;
                    h.xp_sent = h.xp;
                }
            }
        }
        self.held.retain(|h| h.xp > h.xp_sent || h.caps > 0);
        self.open.retain(|o| {
            if o.until <= frame {
                if !o.reward.is_empty() {
                    out.push(o.reward.clone());
                }
                false
            } else {
                true
            }
        });
        if loose > 0.0 {
            out.push(QuestReward { quest: SCRIPT_XP, xp: loose, caps: 0 });
        }
        out
    }
}

/// Per-quest state inside [`TakenRewards`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct QuestRewardGuard {
    /// The host's stage when its current completion's reliable rewards were taken.
    stage: Option<i32>,
    /// `(xp, caps)` pairs already taken via the reliable path at `stage`.
    taken: BTreeSet<(u32, i32)>,
    /// Early payment received on the optional `RewardEarly` lane: `(stage, (paid_xp, paid_caps))`.
    early: Option<(i32, (u32, i32))>,
}

impl QuestRewardGuard {
    fn is_empty(&self) -> bool {
        self.taken.is_empty() && self.early.is_none()
    }
}

/// Per-session guard on a co-op guest against taking the same host quest reward twice
/// within one completion (for example, a live broadcast delivery followed by a `Returns`
/// catch-up replay after a `LOADING_CAP` pause or transient disconnect, or an early
/// `RewardEarly` packet followed by the reliable `Progress::Reward`).
///
/// Keyed per quest (`quest != SCRIPT_XP`) by `(host_stage, xp, caps)`, where `host_stage`
/// is the host's stage for `quest` in [`Game::coop_host_story`], plus an optional early
/// `(stage, (paid_xp, paid_caps))` record for the optional `RewardEarly` lane (#8652).
/// Cleared for a quest when the host's stage for it changes or it restarts after ending,
/// so a genuinely repeatable quest's later completion is still taken.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakenRewards {
    /// Per-quest taken reliable rewards and early payment records.
    by_quest: BTreeMap<FormId, QuestRewardGuard>,
}

impl TakenRewards {
    /// Whether no rewards have been recorded in this session.
    pub fn is_empty(&self) -> bool {
        self.by_quest.is_empty()
    }

    /// Forgets all recorded rewards (leaving a lobby).
    pub fn clear(&mut self) {
        self.by_quest.clear();
    }

    /// Forgets `quest`'s recorded rewards (its host stage changed or it restarted).
    pub fn clear_quest(&mut self, quest: FormId) {
        self.by_quest.remove(&quest);
    }

    /// Updates `quest`'s guard when the host's story entry for `quest` changes: clears it
    /// when a previously ended quest restarts or the stage moves away from the recorded
    /// stage, preserves an early payment when the host's story catches up to that early
    /// payment's stage, and binds an earlier stage-less record when the first story entry
    /// arrives already ended.
    pub fn note_host_quest_change(
        &mut self,
        quest: FormId,
        old: Option<&crate::coop::HostQuestState>,
        new: &crate::coop::HostQuestState,
    ) {
        match old {
            Some(o) if o.ended && !new.ended => {
                self.clear_quest(quest);
            }
            Some(o) if o.stage != new.stage => {
                if let Some(entry) = self.by_quest.get_mut(&quest) {
                    if entry.stage != Some(new.stage) {
                        entry.stage = None;
                        entry.taken.clear();
                    }
                    if entry.early.is_some_and(|(s, _)| s != new.stage) {
                        entry.early = None;
                    }
                    if entry.is_empty() {
                        self.by_quest.remove(&quest);
                    }
                }
            }
            None if new.ended => {
                if let Some(entry) = self.by_quest.get_mut(&quest) {
                    if entry.stage.is_none() && !entry.taken.is_empty() {
                        entry.stage = Some(new.stage);
                    }
                    if entry.early.is_some_and(|(s, _)| s != new.stage) {
                        entry.early = None;
                    }
                    if entry.is_empty() {
                        self.by_quest.remove(&quest);
                    }
                }
            }
            None => {
                self.clear_quest(quest);
            }
            _ => {}
        }
    }

    /// Whether `(quest, stage, xp, caps)` was already taken at `stage`.
    /// Returns `false` for [`SCRIPT_XP`] (no quest stage to track).
    pub fn has(&self, quest: FormId, stage: Option<i32>, xp: u32, caps: i32) -> bool {
        if quest == SCRIPT_XP {
            return false;
        }
        self.by_quest
            .get(&quest)
            .is_some_and(|g| g.stage == stage && g.taken.contains(&(xp, caps)))
    }

    /// Whether an early reward for `(quest, stage)` was already received.
    pub fn has_early(&self, quest: FormId, stage: i32) -> bool {
        if quest == SCRIPT_XP {
            return false;
        }
        self.by_quest
            .get(&quest)
            .is_some_and(|g| g.early.is_some_and(|(s, _)| s == stage))
    }

    /// Whether any reliable completion reward for `quest` was already taken at `stage`.
    pub fn has_any_at(&self, quest: FormId, stage: i32) -> bool {
        if quest == SCRIPT_XP {
            return false;
        }
        self.by_quest
            .get(&quest)
            .is_some_and(|g| g.stage == Some(stage) && !g.taken.is_empty())
    }

    /// Returns `(early_stage, paid_xp, paid_caps)` when an early payment is held for
    /// `quest` matching the guest's current `host_state` (same stage, or while the host's
    /// story has not yet caught up to an ended state).
    pub fn early_paid(&self, quest: FormId, host_state: Option<&crate::coop::HostQuestState>) -> Option<(i32, u32, i32)> {
        if quest == SCRIPT_XP {
            return None;
        }
        let (early_stage, (xp, caps)) = self.by_quest.get(&quest)?.early?;
        let matches = match host_state {
            Some(s) => s.stage == early_stage || !s.ended,
            None => true,
        };
        matches.then_some((early_stage, xp, caps))
    }

    /// Records an early payment `(quest, stage) -> (xp, caps)`. No-op for [`SCRIPT_XP`].
    pub fn record_early(&mut self, quest: FormId, stage: i32, xp: u32, caps: i32) {
        if quest == SCRIPT_XP {
            return;
        }
        self.by_quest.entry(quest).or_default().early = Some((stage, (xp, caps)));
    }

    /// Records `(quest, stage, xp, caps)` as taken for `stage`. If `quest` had entries
    /// from a different host stage, replaces them with `stage`. No-op for [`SCRIPT_XP`].
    pub fn record(&mut self, quest: FormId, stage: Option<i32>, xp: u32, caps: i32) {
        if quest == SCRIPT_XP {
            return;
        }
        let entry = self.by_quest.entry(quest).or_default();
        if entry.stage != stage {
            entry.stage = stage;
            entry.taken.clear();
            if entry.early.is_some_and(|(s, _)| Some(s) != stage) {
                entry.early = None;
            }
        }
        entry.taken.insert((xp, caps));
    }
}

impl Game<'_> {
    /// Whether this guest leaves out the host's completion reward of `quest`: its own game
    /// completed it already and [`REPEAT_DONE_REWARDS`] is off. Script XP no completion
    /// claimed ([`SCRIPT_XP`]) names no quest and is always taken.
    pub fn coop_reward_done_here(&self, quest: FormId) -> bool {
        !REPEAT_DONE_REWARDS && quest != SCRIPT_XP && self.quests.get(&quest).is_some_and(|q| q.completed)
    }

    /// A co-op guest takes a quest's reward the host completed: the XP as `RewardXP`
    /// gives it (this player's perks change it, `crate::experience::award`), and the
    /// caps added as `AddItem` adds them (the "added" note shows). The XP given.
    pub fn take_coop_reward(&mut self, xp: f64, caps: i32) -> Result<f64, String> {
        let gained = if xp > 0.0 { crate::experience::award(self, crate::experience::Source::Script, xp.trunc()) } else { 0.0 };
        if caps > 0 {
            let added = self.world.add_item(FormId::PLAYER_REF, CAPS, caps).map_err(|e| e.to_string())?;
            for (item, count) in added {
                self.emit(crate::trace::EventKind::ItemAdded { to: FormId::PLAYER_REF, item, count, silent: false });
            }
        }
        Ok(gained)
    }

    /// A co-op guest takes an early completion reward from the host on the optional
    /// `RewardEarly` lane (#8652): pays `xp` and `caps` on the first receipt for
    /// `(quest, stage)` and records them in [`TakenRewards`] so the later reliable
    /// `Progress::Reward` pays only the remainder. Duplicate copies for `(quest, stage)`
    /// (or an early packet arriving after the reliable completion at `stage` was already
    /// taken) return `Ok(None)`.
    pub fn take_coop_early_reward(&mut self, quest: FormId, stage: i32, xp: f64, caps: i32) -> Result<Option<f64>, String> {
        let xp_key = xp.clamp(0.0, f64::from(u32::MAX)).trunc() as u32;
        let caps_key = caps.max(0);
        if quest == SCRIPT_XP || (xp_key == 0 && caps_key == 0) {
            return Ok(None);
        }
        if self.coop_rewards_taken.has_early(quest, stage) || self.coop_rewards_taken.has_any_at(quest, stage) {
            return Ok(None);
        }
        let gained = self.take_coop_reward(f64::from(xp_key), caps_key)?;
        self.coop_rewards_taken.record_early(quest, stage, xp_key, caps_key);
        Ok(Some(gained))
    }

    /// A co-op guest takes the host's reward for `quest` at most once per completion
    /// ([`TakenRewards`]): returns `Ok(None)` when the same `(quest, host_stage, xp,
    /// caps)` was already taken this session (e.g. a duplicate `Shared::Reward` or a
    /// catch-up replay alongside a live delivery) or when an early `RewardEarly` payment
    /// already covered the full amount, and `Ok(Some((gained_xp, caps_paid)))` when a
    /// non-zero amount (or remainder) was awarded.
    ///
    /// Script XP with no quest ([`SCRIPT_XP`]) has no quest stage and is always taken so
    /// repeated identical-amount script awards (such as speech checks) are not blocked.
    pub fn take_coop_quest_reward_parts(&mut self, quest: FormId, xp: f64, caps: i32) -> Result<Option<(f64, i32)>, String> {
        let host_state = self.coop_host_story.quests.get(&quest);
        let stage = host_state.map(|s| s.stage);
        let xp_key = xp.clamp(0.0, f64::from(u32::MAX)).trunc() as u32;
        let caps_key = caps.max(0);
        if self.coop_rewards_taken.has(quest, stage, xp_key, caps_key) {
            return Ok(None);
        }
        if let Some((early_stage, paid_xp, paid_caps)) = self.coop_rewards_taken.early_paid(quest, host_state) {
            let rem_xp = xp_key.saturating_sub(paid_xp);
            let rem_caps = caps_key.saturating_sub(paid_caps).max(0);
            let record_stage = Some(early_stage);
            if rem_xp == 0 && rem_caps == 0 {
                self.coop_rewards_taken.record(quest, record_stage, xp_key, caps_key);
                self.coop_rewards_taken.record_early(quest, early_stage, paid_xp.max(xp_key), paid_caps.max(caps_key));
                return Ok(None);
            }
            let gained = self.take_coop_reward(f64::from(rem_xp), rem_caps)?;
            self.coop_rewards_taken.record(quest, record_stage, xp_key, caps_key);
            self.coop_rewards_taken.record_early(quest, early_stage, paid_xp.max(xp_key), paid_caps.max(caps_key));
            return Ok(Some((gained, rem_caps)));
        }
        let gained = self.take_coop_reward(xp, caps)?;
        self.coop_rewards_taken.record(quest, stage, xp_key, caps_key);
        Ok(Some((gained, caps_key)))
    }

    /// [`Self::take_coop_quest_reward_parts`], returning only the XP gained.
    pub fn take_coop_quest_reward(&mut self, quest: FormId, xp: f64, caps: i32) -> Result<Option<f64>, String> {
        Ok(self.take_coop_quest_reward_parts(quest, xp, caps)?.map(|(gained, _)| gained))
    }

    /// Updates the guest's taken-reward guard when the host's story entry for `quest`
    /// changes ([`TakenRewards::note_host_quest_change`]).
    pub fn coop_note_host_quest_change(
        &mut self,
        quest: FormId,
        old: Option<&crate::coop::HostQuestState>,
        new: &crate::coop::HostQuestState,
    ) {
        self.coop_rewards_taken.note_host_quest_change(quest, old, new);
    }

    /// Whether this player's own game has done what gave the host `gift` already: its
    /// quest completed, or its stage done (module notes).
    pub fn coop_gift_done_here(&self, gift: &Gift) -> bool {
        let Some(q) = gift.quest.and_then(|q| self.quests.get(&q)) else { return false };
        q.completed || gift.stage.is_some_and(|s| q.stages_done.contains(&s))
    }

    /// A co-op guest takes a hand-out of the host's scripts (module notes): `gift.batch`
    /// groups one script's items, `last` (the batch and whether this player had cards)
    /// is kept between the calls of a batch. The count given (0: this player keeps what
    /// it has, or did that part of the quest in its own game).
    pub fn take_coop_gift(&mut self, gift: &Gift, last: &mut Option<(u32, bool)>) -> Result<i32, String> {
        self.take_coop_gift_as(gift, last, false)
    }

    /// [`Game::take_coop_gift`], with `every` for split screen's player 2, which gets every
    /// item the host's quests hand out [design: player 2 gets all items, caps
    /// and XP from quests]: a second one of what it holds, and a Caravan deck when it has
    /// cards already ([`gift_given`]). What its own game did already, and an add-on
    /// checkpoint's gear outside it, still stay out (nothing is given twice).
    pub fn take_coop_gift_as(&mut self, gift: &Gift, last: &mut Option<(u32, bool)>, every: bool) -> Result<i32, String> {
        use fnv_sim::forms::ItemKind;
        let Gift { batch, item, count, .. } = *gift;
        if self.coop_gift_done_here(gift) {
            return Ok(0);
        }
        // A unique reward only for a character that claimed a stage of its quest
        // (coop-shared-progress.md §4.1, `crate::coop_uniques`).
        if !self.coop_unique_allowed(item) {
            tracing::info!("co-op: the host's hand-out {}: a unique reward of a quest this character claimed no stage of, so not here", self.data.name(item));
            return Ok(0);
        }
        // An add-on checkpoint's gear (Dead Money's collar): only while its checkpoint
        // holds this player's items (`Game::coop_checkpoint_of`).
        let held_in = match self.coop_checkpoint_of(gift.quest.unwrap_or(item)) {
            crate::coop::CheckpointGear::Free => None,
            crate::coop::CheckpointGear::In(c) => Some(c),
            crate::coop::CheckpointGear::Out => {
                tracing::info!("co-op: the host's hand-out {}: its add-on checkpoint does not hold this player's items, so not here", self.data.name(item));
                return Ok(0);
            }
        };
        let inv = self.world.peek(FormId::PLAYER_REF).and_then(|s| s.inventory.as_ref());
        let has = inv.map_or(0, |i| i.count(item));
        let kind = self.world.forms.item(item).map(|i| i.kind);
        let card = kind == Some(ItemKind::CaravanCard) || self.data.caravan_cards.contains_key(&item);
        // The player's cards are its Caravan collection, not items: each card's script runs
        // AddCardToPlayer and takes the card away (docs/spec-notes/caravan.md §2). A guest
        // owns cards when its collection holds any (design: the deck
        // builder of a guest given Ringo's deck listed none).
        let had_cards = !self.player.caravan.cards.is_empty() || inv.is_some_and(|i| i.groups().any(|(it, _, _)| self.world.forms.item(it).is_some_and(|f| f.kind == ItemKind::CaravanCard)));
        let had = card.then(|| {
            let had = match *last {
                Some((b, had)) if b == batch => had,
                _ => had_cards,
            };
            *last = Some((batch, had));
            had
        });
        let give = gift_given(kind, had, has, self.player.notes.contains(&item), every);
        // Lent by the host's story (`Game::follow_story_gear`: Sunny's script equips the
        // varmint rifle on the host): handed out too, it is this player's to keep.
        // An add-on checkpoint's gear stays that checkpoint's until the way out: what the
        // host's story takes off inside (the collar) goes from here too.
        if let Some(lent) = self.coop_story_gear.get_mut(&item).filter(|l| **l) {
            *lent = false;
            if let Some(c) = held_in {
                self.coop_checkpoint_gear.entry(c).or_default().push((item, 1));
            }
        }
        if !give {
            return Ok(0);
        }
        // A card joins the collection as its script's AddCardToPlayer does on the host;
        // it is not left in the inventory.
        // What is taken here is recorded with the quest and stage that gave it, for the
        // guest's own save to give back unless it claimed that stage
        // (`crate::coop_story::HandOut`, `Game::coop_story_to_undo`).
        let record = |story: &mut crate::coop_story::CoopStory, item: FormId, count: i32, kind: crate::coop_story::HandOutKind| {
            story.record_hand_out(crate::coop_story::HandOut { item, count, kind, quest: gift.quest, stage: gift.stage });
        };
        if kind == Some(ItemKind::Note) {
            self.file_note(item);
            record(&mut self.coop_story, item, 1, crate::coop_story::HandOutKind::Note);
            tracing::info!("co-op: the host's hand-out: note {item} filed with this player's notes");
            return Ok(1);
        }
        if card {
            let n = count.max(1);
            for _ in 0..n {
                crate::caravan::add_card(self, item);
            }
            record(&mut self.coop_story, item, n, crate::coop_story::HandOutKind::Card);
            tracing::info!("co-op: the host's hand-out: Caravan card {item} x{n} to this player's cards ({} now)", self.player.caravan.cards.len());
            return Ok(n);
        }
        // Stacks come whole: Doc Mitchell's 6 bobby pins (a misc item, given only when this
        // player has none) were 1 [design: a found bug]. A weapon or an armour piece is one.
        let n = if matches!(kind, Some(ItemKind::Weapon | ItemKind::Armor)) { 1 } else { count.max(1) };
        let added = self.world.add_item(FormId::PLAYER_REF, item, n).map_err(|e| e.to_string())?;
        for (item, count) in added {
            record(&mut self.coop_story, item, count, crate::coop_story::HandOutKind::Item);
            self.emit(crate::trace::EventKind::ItemAdded { to: FormId::PLAYER_REF, item, count, silent: false });
        }
        if let Some(c) = held_in {
            self.coop_checkpoint_gear.entry(c).or_default().push((item, n));
        }
        Ok(n)
    }
}

/// Whether a guest takes one item of a hand-out (module notes): `kind` the item's,
/// `had_cards` `Some` for a Caravan card (whether this player had cards when its batch
/// began), `has` how many it carries, `filed` a note it has filed already. `every`: split
/// screen's player 2, which gets every item (`Game::take_coop_gift_as`); a note is filed
/// once all the same (a note is not carried, `Game::file_note`).
pub fn gift_given(kind: Option<fnv_sim::forms::ItemKind>, had_cards: Option<bool>, has: i32, filed: bool, every: bool) -> bool {
    use fnv_sim::forms::ItemKind;
    match (had_cards, kind) {
        (Some(had), _) => every || !had,
        (None, Some(ItemKind::Ammo | ItemKind::Aid | ItemKind::CasinoChip | ItemKind::CaravanMoney)) => true,
        // A note is filed with the player's notes, never carried (`Game::file_note`).
        (None, Some(ItemKind::Note)) => !filed,
        (None, _) => every || has == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q1: FormId = FormId(0x0010_4C1D);
    const Q2: FormId = FormId(0x0010_4C1E);

    fn ledger() -> RewardLedger {
        RewardLedger { on: true, ..RewardLedger::default() }
    }

    #[test]
    fn a_result_scripts_hand_outs_are_one_batch_unless_bought() {
        let mut l = ledger();
        l.hand_out(FormId(0x100), 1);
        assert!(l.gifts.is_empty() && l.handed_out(false) == 0, "outside a result script: nothing");
        // As `Game::run_result`: the batch closes while its quest's script still runs.
        l.paying(Some(Q1));
        l.hand_out(FormId(0x100), 1);
        l.hand_out(FormId(0x101), 20);
        assert_eq!(l.handed_out(false), 2);
        l.paying(None);
        let g = |item, count| Gift { batch: 1, item: FormId(item), count, quest: Some(Q1), stage: None };
        assert_eq!(l.gifts, vec![g(0x100, 1), g(0x101, 20)]);
        l.paying(Some(Q1));
        l.hand_out(FormId(0x102), 1);
        l.paying(None);
        assert_eq!(l.handed_out(true), 0, "a purchase stays the buyer's");
        assert_eq!(l.gifts.len(), 2);
    }

    /// A quest's script hands out for its quest at its stage; an object's script for the
    /// quest it names or moves; one that names and moves none, or takes from the player,
    /// hands out nothing.
    #[test]
    fn quest_and_object_scripts_hand_out_for_their_quest_only() {
        let mut l = ledger();
        // A quest's GameMode block.
        assert!(l.open_script(Some((Q1, Some(10)))));
        assert!(!l.open_script(None), "a run inside a run is the outer one's");
        l.hand_out(FormId(0x100), 1);
        assert_eq!(l.close_script(), 1);
        // An object's script that names no quest but sets Q2's stage 20.
        assert!(l.open_script(None));
        l.hand_out(FormId(0x101), 2);
        l.quest_moved(Q2, Some(20));
        assert_eq!(l.close_script(), 1);
        // A pickup: no quest.
        assert!(l.open_script(None));
        l.hand_out(FormId(0x102), 1);
        assert_eq!(l.close_script(), 0);
        // An exchange: the player gave something.
        assert!(l.open_script(Some((Q1, None))));
        l.took_from_player();
        l.hand_out(FormId(0x103), 1);
        assert_eq!(l.close_script(), 0);
        assert_eq!(
            l.gifts,
            vec![
                Gift { batch: 1, item: FormId(0x100), count: 1, quest: Some(Q1), stage: Some(10) },
                Gift { batch: 2, item: FormId(0x101), count: 2, quest: Some(Q2), stage: Some(20) },
            ]
        );
        // Off (a guest, a solo game): nothing opens.
        let mut off = RewardLedger::default();
        assert!(!off.open_script(Some((Q1, None))));
    }

    /// A stage's hand-out names the stage; a line of another quest said inside that
    /// stage's script names its own quest and no stage, and one batch holds both.
    #[test]
    fn a_hand_out_names_the_stage_of_its_own_quest_only() {
        let mut l = ledger();
        l.stage = Some((Q1, 40));
        l.paying(Some(Q1));
        l.hand_out(FormId(0x100), 1);
        let outer = l.paying(Some(Q2));
        l.hand_out(FormId(0x101), 30);
        l.paying(outer);
        assert_eq!(l.handed_out(false), 2);
        l.paying(None);
        l.stage = None;
        assert_eq!(
            l.gifts,
            vec![
                Gift { batch: 1, item: FormId(0x100), count: 1, quest: Some(Q1), stage: Some(40) },
                Gift { batch: 1, item: FormId(0x101), count: 30, quest: Some(Q2), stage: None },
            ]
        );
    }

    #[test]
    fn pay_from_a_quests_line_waits_for_its_completion() {
        let mut l = ledger();
        // A line of Q1 pays 50 caps in its result scripts ...
        let before = l.paying(Some(Q1));
        l.gain(100, 0.0, 30);
        l.gain(101, 0.0, 20);
        l.paying(before);
        // ... a line of Q2 pays the host alone, and Q1 completes 5 s later with its XP.
        l.paying(Some(Q2));
        l.gain(200, 0.0, 5);
        l.paying(None);
        l.gain(400, 50.0, 0);
        l.completed(400, Q1);
        assert_eq!(l.due(400 + AFTER), vec![QuestReward { quest: Q1, xp: 50.0, caps: 50 }]);
        // Held caps are given once.
        l.completed(500, Q1);
        assert_eq!(l.due(500 + AFTER), vec![]);
    }

    #[test]
    fn a_completion_takes_pay_held_for_another_quest_in_its_frame() {
        let mut l = ledger();
        // A line of Q2 pays and completes Q1.
        l.paying(Some(Q2));
        l.gain(100, 0.0, 25);
        l.gain(100, 75.0, 0);
        l.paying(None);
        l.completed(100, Q1);
        assert_eq!(l.due(100 + AFTER), vec![QuestReward { quest: Q1, xp: 75.0, caps: 25 }]);
        l.completed(300, Q2);
        assert_eq!(l.due(300 + AFTER), vec![]);
    }

    #[test]
    fn a_gain_outside_the_quests_scripts_is_not_held() {
        let mut l = ledger();
        l.paying(Some(Q1));
        l.paying(None);
        l.gain(101, 0.0, 40);
        l.completed(400, Q1);
        assert_eq!(l.due(400 + AFTER), vec![]);
    }

    #[test]
    fn off_keeps_nothing() {
        let mut l = RewardLedger::default();
        l.gain(10, 100.0, 50);
        l.completed(10, Q1);
        assert!(l.due(1000).is_empty());
    }

    #[test]
    fn a_completion_takes_the_gains_just_before_and_after() {
        let mut l = ledger();
        // Too long before: not this quest's; script XP of its own.
        l.gain(100, 25.0, 0);
        // A dialogue result script pays, then sets the completing stage.
        l.gain(200, 100.0, 0);
        l.gain(200, 0.0, 150);
        l.completed(201, Q1);
        assert_eq!(l.due(201 + AFTER - 1), [QuestReward { quest: SCRIPT_XP, xp: 25.0, caps: 0 }], "only the older script XP while the window is open");
        // The quest script pays on its next run.
        l.gain(205, 50.0, 25);
        assert_eq!(l.due(201 + AFTER), [QuestReward { quest: Q1, xp: 150.0, caps: 175 }]);
        assert!(l.due(10_000).is_empty(), "each reward once");
        // Gains after the window are not that quest's: script XP of their own.
        l.gain(400, 10.0, 0);
        l.completed(400 + BEFORE + 1, Q2);
        assert_eq!(l.due(10_000), [QuestReward { quest: SCRIPT_XP, xp: 10.0, caps: 0 }], "a quest that gave nothing has no reward");
    }

    #[test]
    fn script_xp_no_completion_claims_goes_on_its_own() {
        let mut l = ledger();
        // Hold behaviour (switch off): waits WAIT / BEFORE frames before going as SCRIPT_XP.
        l.send_loose_now = false;
        // Deputy Beagle's rescue line (a line of a quest that does not complete then)
        // gives 25 XP and 10 caps.
        l.paying(Some(Q1));
        l.gain(100, 25.0, 10);
        l.paying(None);
        assert!(l.due(100 + WAIT).is_empty(), "it waits for its quest");
        assert_eq!(l.due(101 + WAIT), [QuestReward { quest: SCRIPT_XP, xp: 25.0, caps: 0 }]);
        assert!(l.due(5_000).is_empty(), "once");
        // The caps still wait for the quest's completion; the XP went already.
        l.completed(6_000, Q1);
        assert_eq!(l.due(6_000 + AFTER), [QuestReward { quest: Q1, xp: 0.0, caps: 10 }]);
        // XP outside any result script (a quest script's RewardXP): once no completion
        // can claim it.
        l.gain(7_000, 40.0, 0);
        assert!(l.due(7_000 + BEFORE).is_empty());
        assert_eq!(l.due(7_001 + BEFORE), [QuestReward { quest: SCRIPT_XP, xp: 40.0, caps: 0 }]);
    }

    /// Issue #8656: a loose XP gain is paid at once via `SCRIPT_XP` (caps stay held), and
    /// a later completion claiming it excludes the already-sent XP while paying any unsent
    /// XP and all caps (both on `early` and `due`).
    #[test]
    fn loose_script_xp_is_paid_at_once_and_later_completion_pays_remainder_and_caps() {
        let mut l = ledger();
        l.gain(100, 40.0, 75);
        assert_eq!(
            l.due(100),
            vec![QuestReward { quest: SCRIPT_XP, xp: 40.0, caps: 0 }],
            "loose XP goes immediately; caps wait for a completion"
        );
        assert!(l.due(105).is_empty(), "not emitted again while still inside BEFORE");

        // A completion within BEFORE adds its own XP and caps: early() and due() exclude
        // the 40 XP already paid and keep all caps.
        l.gain(110, 60.0, 25);
        l.completed_at(110, Q1, 50);
        assert_eq!(
            l.early(110),
            vec![EarlyReward { quest: Q1, stage: 50, xp: 60.0, caps: 100 }],
            "early lane carries only unsent XP and full caps"
        );
        assert!(l.due(110).is_empty(), "nothing loose left while completion window is open");

        // Extra gains during AFTER belong to Q1's completion.
        l.gain(115, 15.0, 10);
        assert_eq!(
            l.due(110 + AFTER),
            vec![QuestReward { quest: Q1, xp: 75.0, caps: 110 }],
            "completion pays only unsent XP and all caps"
        );
        assert!(l.due(10_000).is_empty(), "each reward once");
    }

    /// Issue #8656: XP from a paying quest's result script is paid at once via `SCRIPT_XP`,
    /// is never sent again when `WAIT` expires, and the quest's later completion excludes it
    /// (keeping caps in full, or omitting an empty completion reward).
    #[test]
    fn held_result_script_xp_is_paid_at_once_and_completion_excludes_it() {
        let mut l = ledger();
        l.paying(Some(Q1));
        l.gain(100, 25.0, 50);
        l.paying(None);
        assert_eq!(
            l.due(100),
            vec![QuestReward { quest: SCRIPT_XP, xp: 25.0, caps: 0 }],
            "held result-script XP goes at once; caps stay held"
        );
        assert!(l.due(101 + WAIT).is_empty(), "already-sent held XP is not sent again after WAIT");

        l.completed_at(2_000, Q1, 100);
        assert_eq!(
            l.early(2_000),
            vec![EarlyReward { quest: Q1, stage: 100, xp: 0.0, caps: 50 }],
            "early lane still delivers the held caps"
        );
        assert_eq!(
            l.due(2_000 + AFTER),
            vec![QuestReward { quest: Q1, xp: 0.0, caps: 50 }],
            "completion excludes already-sent XP and pays caps in full"
        );

        // Held XP with no caps: once paid early, an empty completion produces no reward.
        l.paying(Some(Q2));
        l.gain(3_000, 35.0, 0);
        l.paying(None);
        assert_eq!(l.due(3_000), vec![QuestReward { quest: SCRIPT_XP, xp: 35.0, caps: 0 }]);
        l.completed_at(3_100, Q2, 100);
        assert!(l.early(3_100).is_empty());
        assert!(l.due(3_100 + AFTER).is_empty());
        assert!(l.due(5_000).is_empty());
    }

    /// Issue #8656: loose gains already paid at once are not sent a second time when they
    /// expire unclaimed past `BEFORE`.
    #[test]
    fn expired_unclaimed_loose_gains_are_not_sent_twice() {
        let mut l = ledger();
        l.gain(100, 30.0, 20);
        assert_eq!(l.due(100), vec![QuestReward { quest: SCRIPT_XP, xp: 30.0, caps: 0 }]);
        assert!(l.due(100 + BEFORE).is_empty());
        assert!(l.due(101 + BEFORE).is_empty(), "expired loose gain is not sent a second time");
        assert!(l.due(1_000).is_empty());
    }

    /// Issue #8656: across loose, held (same-quest and cross-quest within `BEFORE`),
    /// same-frame completion, and `AFTER`-window gains, total XP and claimed caps sent
    /// equal what the host received with zero double pay.
    #[test]
    fn no_double_pay_across_loose_held_and_completion_paths() {
        let mut l = ledger();
        let mut sent_xp = 0.0;
        let mut sent_caps = 0;
        let drain = |l: &mut RewardLedger, frame: u64, xp: &mut f64, caps: &mut i32| {
            for r in l.due(frame) {
                *xp += r.xp;
                *caps += r.caps;
            }
        };

        // Loose gain that will expire unclaimed (caps stay the host's).
        l.gain(10, 10.0, 5);
        drain(&mut l, 10, &mut sent_xp, &mut sent_caps);
        assert_eq!((sent_xp, sent_caps), (10.0, 0));

        // Held gain for Q1.
        l.paying(Some(Q1));
        l.gain(100, 20.0, 15);
        l.paying(None);
        drain(&mut l, 100, &mut sent_xp, &mut sent_caps);
        assert_eq!((sent_xp, sent_caps), (30.0, 0));

        // Held gain for Q2 within BEFORE of Q1's completion.
        l.paying(Some(Q2));
        l.gain(110, 30.0, 25);
        l.paying(None);
        drain(&mut l, 110, &mut sent_xp, &mut sent_caps);
        assert_eq!((sent_xp, sent_caps), (60.0, 0));

        // Loose gain within BEFORE of Q1's completion.
        l.gain(115, 40.0, 35);
        drain(&mut l, 115, &mut sent_xp, &mut sent_caps);
        assert_eq!((sent_xp, sent_caps), (100.0, 0));

        // Same-frame gain + Q1 completion, followed by an AFTER-window gain.
        l.paying(Some(Q1));
        l.gain(120, 50.0, 0);
        l.paying(None);
        l.completed_at(120, Q1, 100);
        drain(&mut l, 120, &mut sent_xp, &mut sent_caps);
        l.gain(125, 60.0, 45);
        drain(&mut l, 125, &mut sent_xp, &mut sent_caps);
        drain(&mut l, 120 + AFTER, &mut sent_xp, &mut sent_caps);

        // Q2 completing later must not re-pay what Q1 already claimed.
        l.completed_at(300, Q2, 100);
        drain(&mut l, 300 + AFTER, &mut sent_xp, &mut sent_caps);
        drain(&mut l, 5_000, &mut sent_xp, &mut sent_caps);

        assert_eq!(sent_xp, 10.0 + 20.0 + 30.0 + 40.0 + 50.0 + 60.0);
        assert_eq!(sent_caps, 15 + 25 + 35 + 45);
    }

    /// Issue #8656: with `send_loose_now` off (e.g. a guest sitting out a questline),
    /// held and loose XP keep the old hold behaviour and go under the completing quest;
    /// toggling the switch mid-session never double-pays.
    #[test]
    fn switch_off_keeps_old_hold_behaviour_for_loose_and_held_gains() {
        let mut l = ledger();
        l.send_loose_now = false;

        l.paying(Some(Q1));
        l.gain(100, 25.0, 50);
        l.paying(None);
        assert!(l.due(100).is_empty(), "held XP waits while switch is off");
        assert!(l.due(400).is_empty(), "still held before WAIT");

        l.gain(490, 15.0, 10);
        assert!(l.due(490).is_empty(), "loose XP waits BEFORE frames while switch is off");

        l.completed_at(500, Q1, 100);
        assert_eq!(l.early(500), vec![EarlyReward { quest: Q1, stage: 100, xp: 40.0, caps: 60 }]);
        assert_eq!(
            l.due(500 + AFTER),
            vec![QuestReward { quest: Q1, xp: 40.0, caps: 60 }],
            "completion claims full held and recent XP under Q1"
        );

        // Switching off after an immediate send does not re-send on expiry.
        l.send_loose_now = true;
        l.gain(700, 12.0, 0);
        assert_eq!(l.due(700), vec![QuestReward { quest: SCRIPT_XP, xp: 12.0, caps: 0 }]);
        l.send_loose_now = false;
        assert!(l.due(701 + BEFORE).is_empty(), "already-sent XP is not sent again on expiry");
    }

    #[test]
    fn two_quests_in_one_window_each_take_their_own() {
        let mut l = ledger();
        l.gain(10, 100.0, 0);
        l.completed(10, Q1);
        l.gain(11, 0.0, 30);
        l.completed(12, Q2);
        l.gain(13, 200.0, 0);
        assert_eq!(l.due(12 + AFTER), [QuestReward { quest: Q1, xp: 100.0, caps: 30 }, QuestReward { quest: Q2, xp: 200.0, caps: 0 }]);
    }

    #[test]
    fn losses_are_not_rewards() {
        let mut l = ledger();
        l.gain(10, -50.0, 0);
        l.gain(10, 0.0, -20);
        l.completed(10, Q1);
        assert!(l.due(10 + AFTER).is_empty());
    }

    /// An online guest keeps what it holds; split screen's player 2 gets every item.
    #[test]
    fn split_screen_player_two_gets_every_item() {
        use fnv_sim::forms::ItemKind;
        let weapon = Some(ItemKind::Weapon);
        assert!(gift_given(weapon, None, 0, false, false), "a guest with none gets one");
        assert!(!gift_given(weapon, None, 1, false, false), "a guest keeps its own");
        assert!(gift_given(weapon, None, 1, false, true), "player 2 gets a second");
        assert!(gift_given(Some(ItemKind::Misc), None, 3, false, true));
        assert!(!gift_given(Some(ItemKind::CaravanCard), Some(true), 0, false, false), "one deck for a guest");
        assert!(gift_given(Some(ItemKind::CaravanCard), Some(true), 0, false, true), "player 2's deck too");
        assert!(gift_given(Some(ItemKind::CaravanCard), Some(false), 0, false, false));
        for every in [false, true] {
            assert!(gift_given(Some(ItemKind::Ammo), None, 50, false, every));
            assert!(gift_given(Some(ItemKind::Aid), None, 5, false, every));
            assert!(!gift_given(Some(ItemKind::Note), None, 0, true, every), "a note is filed once");
            assert!(gift_given(Some(ItemKind::Note), None, 0, false, every));
        }
    }

    fn empty_game() -> (crate::data::GameData, fnv_sim::FormStore, fnv_sim::RefTable) {
        let plugins: &[fnv_esm::Plugin] = &[];
        let lo = fnv_esm::LoadOrder::new(plugins).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
        let schema = fnv_esm::Schema::load_dir(root.join("fnv")).unwrap();
        let path = root.join("script/functions.json");
        let catalog: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let forms = fnv_sim::FormStore::build(&lo, &schema);
        let refs = fnv_sim::RefTable::build(&lo, &schema);
        let data = crate::data::GameData::build(&lo, &schema, fnv_script::FunctionTable::load(&path).unwrap(), &catalog, &refs);
        (data, forms, refs)
    }

    fn guest_game<'a>(data: &'a crate::data::GameData, forms: &'a fnv_sim::FormStore, refs: &'a fnv_sim::RefTable) -> Game<'a> {
        let mut g = Game::new(data, fnv_sim::World::new(forms, refs, fnv_sim::SimConfig::default()), crate::game::GameConfig::default());
        g.new_game();
        g.coop_guest = true;
        g
    }

    /// A duplicate reward for the same quest completion (e.g. live delivery + catch-up
    /// replay) changes the guest's XP once; a different quest with the same XP still lands.
    #[test]
    fn duplicate_quest_reward_is_taken_once() {
        let (data, forms, refs) = empty_game();
        let mut g = guest_game(&data, &forms, &refs);
        let xp0 = g.player.xp;
        let done = crate::coop::HostQuestState { stage: 100, ended: true, ..Default::default() };
        g.coop_host_story.quests.insert(Q1, done.clone());
        g.coop_host_story.quests.insert(Q2, done);

        assert_eq!(g.take_coop_quest_reward(Q1, 250.0, 0).unwrap(), Some(250.0));
        assert_eq!(g.player.xp, xp0 + 250.0);
        assert_eq!(g.take_coop_quest_reward(Q1, 250.0, 0).unwrap(), None, "duplicate delivery is ignored");
        assert_eq!(g.player.xp, xp0 + 250.0, "guest XP unchanged on duplicate");

        assert_eq!(g.take_coop_quest_reward(Q2, 250.0, 0).unwrap(), Some(250.0), "another quest is independent");
        assert_eq!(g.player.xp, xp0 + 500.0);
    }

    /// A genuinely repeatable quest completed again later (reset back to stage 0 then
    /// completed at stage 100 again, or advancing to a later stage, or in a new session)
    /// is still taken once per completion.
    #[test]
    fn repeatable_quest_second_completion_is_taken_after_stage_change() {
        let (data, forms, refs) = empty_game();
        let mut g = guest_game(&data, &forms, &refs);
        let xp0 = g.player.xp;
        let done = crate::coop::HostQuestState { stage: 100, ended: true, ..Default::default() };
        let reset = crate::coop::HostQuestState { stage: 0, running: true, ended: false, ..Default::default() };

        // First completion at stage 100.
        g.coop_host_story.quests.insert(Q1, done.clone());
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(150.0));
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None);
        assert_eq!(g.player.xp, xp0 + 150.0);

        // Host resets the repeatable quest, then completes it at stage 100 a second time.
        g.coop_host_story.quests.insert(Q1, reset.clone());
        g.coop_note_host_quest_change(Q1, Some(&done), &reset);
        g.coop_host_story.quests.insert(Q1, done.clone());
        g.coop_note_host_quest_change(Q1, Some(&reset), &done);
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(150.0), "second completion is taken");
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None, "duplicate of second completion is ignored");
        assert_eq!(g.player.xp, xp0 + 300.0);

        // Moving to a different host stage also allows the new stage's reward.
        let stage200 = crate::coop::HostQuestState { stage: 200, ended: true, ..Default::default() };
        g.coop_host_story.quests.insert(Q1, stage200);
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(150.0));
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None);
        assert_eq!(g.player.xp, xp0 + 450.0);

        // Leaving the lobby forgets the session's taken rewards.
        g.coop_forget_host_quests();
        assert!(g.coop_rewards_taken.is_empty());
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(150.0));
        assert_eq!(g.player.xp, xp0 + 600.0);
    }

    /// Loose script XP (`SCRIPT_XP`, e.g. speech checks) is not suppressed when the same
    /// amount arrives again; a quest reward arriving before the first ended story entry is
    /// still deduped once that story entry arrives; caps participate in the key.
    #[test]
    fn script_xp_and_pre_story_reward_and_caps_key() {
        let (data, forms, refs) = empty_game();
        let mut g = guest_game(&data, &forms, &refs);
        let xp0 = g.player.xp;

        // Two separate 25-XP script awards (no quest) both land.
        assert_eq!(g.take_coop_quest_reward(SCRIPT_XP, 25.0, 0).unwrap(), Some(25.0));
        assert_eq!(g.take_coop_quest_reward(SCRIPT_XP, 25.0, 0).unwrap(), Some(25.0));
        assert_eq!(g.player.xp, xp0 + 50.0);

        // Reward arrives before Q1 is in coop_host_story, then story arrives already ended.
        assert_eq!(g.take_coop_quest_reward(Q1, 100.0, 0).unwrap(), Some(100.0));
        let done = crate::coop::HostQuestState { stage: 100, ended: true, ..Default::default() };
        g.coop_host_story.quests.insert(Q1, done.clone());
        g.coop_note_host_quest_change(Q1, None, &done);
        assert_eq!(g.take_coop_quest_reward(Q1, 100.0, 0).unwrap(), None, "bound to stage 100, duplicate still ignored");
        assert_eq!(g.player.xp, xp0 + 150.0);

        // TakenRewards keys include caps alongside quest, stage, and xp.
        let mut taken = TakenRewards::default();
        assert!(!taken.has(Q2, Some(50), 100, 50));
        taken.record(Q2, Some(50), 100, 50);
        assert!(taken.has(Q2, Some(50), 100, 50));
        assert!(!taken.has(Q2, Some(50), 100, 75), "different caps is distinct");
        assert!(!taken.has(Q2, Some(60), 100, 50), "different stage is distinct");
        // A stage-0 repeatable quest resetting (ended true -> false at same stage 0) clears it.
        let ended0 = crate::coop::HostQuestState { stage: 0, ended: true, ..Default::default() };
        let reset0 = crate::coop::HostQuestState { stage: 0, running: true, ended: false, ..Default::default() };
        taken.record(Q2, Some(0), 100, 50);
        assert!(taken.has(Q2, Some(0), 100, 50));
        taken.note_host_quest_change(Q2, Some(&ended0), &reset0);
        assert!(!taken.has(Q2, Some(0), 100, 50));
    }

    /// `RewardLedger::early` yields each completion's already-known XP/caps once with its
    /// completion stage, while `RewardLedger::due` still emits the full amount after `AFTER`.
    #[test]
    fn ledger_early_yields_known_part_once_while_due_keeps_full_amount() {
        let mut l = ledger();
        // Pre-completion gains (held + recent) are known immediately when the quest completes.
        l.paying(Some(Q1));
        l.gain(100, 0.0, 50);
        l.paying(None);
        l.gain(200, 100.0, 0);
        l.completed_at(201, Q1, 100);

        assert_eq!(
            l.early(201),
            vec![EarlyReward { quest: Q1, stage: 100, xp: 100.0, caps: 50 }],
            "early yields known part immediately"
        );
        assert!(l.early(201).is_empty(), "each completion's early part is yielded once");
        assert!(l.early(205).is_empty(), "still once after later frames");

        // A quest script adds more XP/caps during the AFTER window: due() carries the FULL sum.
        l.gain(205, 50.0, 25);
        assert!(l.early(205).is_empty(), "early is not emitted a second time");
        assert_eq!(l.due(201 + AFTER), vec![QuestReward { quest: Q1, xp: 150.0, caps: 75 }]);

        // A completion with 0 gains at completion waits; if a script pays on frame + 2, early
        // yields it then (still well before AFTER).
        l.completed_at(400, Q2, 50);
        assert!(l.early(400).is_empty(), "nothing known yet");
        l.gain(402, 75.0, 0);
        assert_eq!(l.early(402), vec![EarlyReward { quest: Q2, stage: 50, xp: 75.0, caps: 0 }]);
        assert!(l.early(403).is_empty(), "once");
        assert_eq!(l.due(400 + AFTER), vec![QuestReward { quest: Q2, xp: 75.0, caps: 0 }]);
    }

    /// #8656: a guest with quest sync off (design §3 takes every reward then) pays the early
    /// part at once, the reliable full reward pays only the rest, and a re-fire pays nothing.
    #[test]
    fn sharing_off_guest_pays_early_then_reliable_once() {
        let (data, forms, refs) = empty_game();
        let mut g = guest_game(&data, &forms, &refs);
        g.player.quest_sync.on = Some(false);
        let xp0 = g.player.xp;
        let done = crate::coop::HostQuestState { stage: 100, ended: true, ..Default::default() };
        g.coop_host_story.quests.insert(Q1, done);
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), Some(100.0));
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), None, "a second copy pays nothing");
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(50.0), "the reliable reward pays the rest");
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None, "a re-fire pays nothing");
        assert_eq!(g.player.xp, xp0 + 150.0);
    }

    /// Guest early-reward timing (#8652):
    /// - early (full or partial) then reliable full pays the full amount once;
    /// - full without early pays once;
    /// - three early copies pay once;
    /// - a re-fired reliable Reward pays zero;
    /// - a repeatable quest's next completion (stage change / reset) pays again.
    #[test]
    fn early_reward_remainder_dedupe_and_repeatable_quest() {
        let (data, forms, refs) = empty_game();
        let mut g = guest_game(&data, &forms, &refs);
        let xp0 = g.player.xp;
        let pre = crate::coop::HostQuestState { stage: 50, running: true, ended: false, ..Default::default() };
        let done = crate::coop::HostQuestState { stage: 100, ended: true, ..Default::default() };
        let reset = crate::coop::HostQuestState { stage: 0, running: true, ended: false, ..Default::default() };

        // 1. Three early copies arrive BEFORE host story updates (50 -> 100): pays once.
        g.coop_host_story.quests.insert(Q1, pre.clone());
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), Some(100.0));
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), None, "second copy ignored");
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), None, "third copy ignored");
        assert_eq!(g.player.xp, xp0 + 100.0);

        // Host story catches up from stage 50 -> 100 (ended): early record for 100 is preserved.
        g.coop_host_story.quests.insert(Q1, done.clone());
        g.coop_note_host_quest_change(Q1, Some(&pre), &done);

        // Reliable Reward arrives with full amount (150 XP = 100 early + 50 later): pays only 50 remainder.
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), Some(50.0));
        assert_eq!(g.player.xp, xp0 + 150.0);

        // Re-fired reliable Reward pays zero; late early copy also pays zero.
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None);
        assert_eq!(g.take_coop_early_reward(Q1, 100, 100.0, 0).unwrap(), None);
        assert_eq!(g.player.xp, xp0 + 150.0);

        // 2. Early already paid the entire reward (200 XP): reliable full (200 XP) pays 0 and marks taken.
        g.coop_host_story.quests.insert(Q2, done.clone());
        assert_eq!(g.take_coop_early_reward(Q2, 100, 200.0, 0).unwrap(), Some(200.0));
        assert_eq!(g.take_coop_quest_reward(Q2, 200.0, 0).unwrap(), None, "remainder is zero");
        assert_eq!(g.take_coop_quest_reward(Q2, 200.0, 0).unwrap(), None, "re-fire is zero");
        assert_eq!(g.player.xp, xp0 + 350.0);

        // 3. Repeatable quest Q1 resets (100 ended -> 0 running) and completes at 100 again: pays again.
        g.coop_host_story.quests.insert(Q1, reset.clone());
        g.coop_note_host_quest_change(Q1, Some(&done), &reset);
        assert_eq!(g.take_coop_early_reward(Q1, 100, 150.0, 0).unwrap(), Some(150.0));
        g.coop_host_story.quests.insert(Q1, done.clone());
        g.coop_note_host_quest_change(Q1, Some(&reset), &done);
        assert_eq!(g.take_coop_quest_reward(Q1, 150.0, 0).unwrap(), None, "full already paid early");
        assert_eq!(g.player.xp, xp0 + 500.0);

        // 4. Full without any early part (all early copies lost / old host) on a new stage pays once.
        let stage200 = crate::coop::HostQuestState { stage: 200, ended: true, ..Default::default() };
        g.coop_host_story.quests.insert(Q1, stage200.clone());
        g.coop_note_host_quest_change(Q1, Some(&done), &stage200);
        assert_eq!(g.take_coop_quest_reward(Q1, 125.0, 0).unwrap(), Some(125.0));
        assert_eq!(g.take_coop_quest_reward(Q1, 125.0, 0).unwrap(), None);
        // A late UDP early copy arriving after reliable completion at stage 200 pays zero.
        assert_eq!(g.take_coop_early_reward(Q1, 200, 125.0, 0).unwrap(), None);
        assert_eq!(g.player.xp, xp0 + 625.0);

        // 5. TakenRewards early caps + saturation check directly.
        let mut taken = TakenRewards::default();
        taken.record_early(Q1, 100, 100, 40);
        assert!(taken.has_early(Q1, 100));
        assert_eq!(taken.early_paid(Q1, Some(&done)), Some((100, 100, 40)));
        // Moving host stage to 200 clears early for 100.
        taken.note_host_quest_change(Q1, Some(&done), &stage200);
        assert!(!taken.has_early(Q1, 100));
        assert_eq!(taken.early_paid(Q1, Some(&stage200)), None);
    }
}
