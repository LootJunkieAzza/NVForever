//! Whose line it is, when the actor the player talks to says it for somebody else
//! (docs/spec-notes/dialogue.md §4.1). Old World Blues holds the whole talk with the
//! Think Tank through Dr. Klein: a line's condition lets him say it while its fixed
//! speaker (INFO ANAM) is the member whose voice is heard. The original keeps his name
//! and the view on him. The tweak Show Who Is Speaking (`Tweaks::show_line_speaker`, off
//! by default) shows the member instead.
//!
//! Only what is shown and heard follows [`Game::shown_speaker`]: the name, the view, where
//! the voice and its mouth are, the response's own idle. The conversation stays with its
//! actor for everything that decides: conditions, scripts, Say Once, who may end it.

//!
//! With the tweak on, the group also turns to whom a line is said
//! ([`Game::talk_faces`]): the one who speaks and the member spoken to face each other, and
//! one who speaks to the player faces the player. No record names the listener, so a short
//! rule does ([`Game::line_addressee`]).

use crate::data::InfoDef;
use crate::game::Game;
use fnv_sim::FormId;

/// The speaker a line names in place of `base`, who may say it: its fixed speaker is
/// another, and a `GetIsID <base> == 1` of its own lets `base` say it in the other's
/// stead. A line any member of a group may say (GetIsVoiceType, GetInFaction …) or one
/// let through by its quest's conditions alone is not one [design: only the shape the
/// Think Tank's lines have].
pub fn said_for(line: &InfoDef, base: FormId) -> Option<FormId> {
    let fixed = line.speaker.filter(|s| *s != base)?;
    let ids = || line.conditions.iter().filter_map(crate::holotapes::is_id);
    (ids().any(|i| i == base) && !ids().any(|i| i == fixed)).then_some(fixed)
}

/// Where `text` calls someone who goes by `name`: the last word of the name ("Doctor
/// Nobody": "Nobody") standing alone between punctuation or the text's ends, as in "No,
/// Nobody, not now", "Dr. Nobody!" or "Doctor Nobody?". A name in the middle of a sentence
/// speaks about someone; so does one in quotation marks. The names are the records', so a
/// translation works as far as its texts use them.
fn calls(text: &str, name: &str) -> Option<usize> {
    const QUOTES: [char; 3] = ['"', '\u{201C}', '\u{201D}'];
    let (title, last) = match name.trim().rsplit_once(char::is_whitespace) {
        Some((t, l)) => (t.trim(), l),
        None => ("", name.trim()),
    };
    if last.is_empty() {
        return None;
    }
    // Lowercased letter by letter, so that places stay places.
    let low = |s: &str| -> Vec<char> { s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect() };
    let (text, title, last) = (low(text), low(title), low(last));
    let ends = |c: char| matches!(c, ',' | '.' | '!' | '?' | ':' | ';' | '*' | '}' | ']' | '\u{2026}');
    (0..text.len()).find(|&i| {
        if !text[i..].starts_with(&last) {
            return false;
        }
        let trimmed = |t: &[char]| t.iter().rposition(|c| !c.is_whitespace()).map_or(0, |k| k + 1);
        let close = i > 0 && !text[i - 1].is_whitespace() && !ends(text[i - 1]);
        let mut head = &text[..trimmed(&text[..i])];
        if !title.is_empty() && head.len() < i && head.ends_with(&title) {
            head = &head[..trimmed(&head[..head.len() - title.len()])];
        }
        let before = head.last().is_none_or(|&c| ends(c)) || (head.len() == 1 && head[0] == '-');
        let tail = &text[i + last.len()..];
        let after = match tail {
            [] => true,
            [c, q, ..] if ends(*c) => !QUOTES.contains(q),
            [c] => ends(*c),
            [' ', '-' | '\u{2013}' | '\u{2014}', ..] => true,
            _ => false,
        };
        before && after && (!close || i == 1)
    })
}

impl Game<'_> {
    /// The reference whose line `info` is when `actor` says it for somebody else
    /// ([`said_for`]): the one reference of the fixed speaker that is in the actor's cell,
    /// enabled and alive. `None`: it is the actor's own line, or there is no such reference
    /// (the end slides' narrator speaks for people who are elsewhere), or more than one, or
    /// it goes by the same name as the actor (soldiers who share their lines) [design].
    pub fn line_speaker(&self, actor: FormId, info: FormId) -> Option<FormId> {
        let fixed = said_for(self.dialogue_view().info(&info)?, crate::functions::base_of(self, actor)?)?;
        self.beside(actor, fixed)
    }

    /// The one reference of `fixed` in `actor`'s cell, as [`Game::line_speaker`] wants it.
    fn beside(&self, actor: FormId, fixed: FormId) -> Option<FormId> {
        let cell = self.cell_of(actor)?;
        let mut here = self.world.placed.by_cell.get(&cell).cloned().unwrap_or_default();
        self.world.changed_in_cell(cell, &mut here);
        here.sort_unstable();
        here.dedup();
        let mut found = here.into_iter().filter(|&r| {
            (r == fixed || crate::functions::base_of(self, r) == Some(fixed)) && r != actor && self.cell_of(r) == Some(cell) && self.present(r) && !self.is_dead(r)
        });
        let one = found.next().filter(|_| found.next().is_none())?;
        (self.goes_by(one) != self.goes_by(actor)).then_some(one)
    }

    /// The group `actor` talks for in the quest of the line `info`: everybody beside it
    /// whom some line of that quest it may say belongs to. Empty for nearly everyone.
    fn talks_for(&self, actor: FormId, info: FormId) -> Vec<FormId> {
        let Some(base) = crate::functions::base_of(self, actor) else { return Vec::new() };
        let Some(quest) = self.dialogue_view().info(&info).and_then(|d| d.quest) else { return Vec::new() };
        let fixed: std::collections::BTreeSet<FormId> = self.data.infos.values().filter(|d| d.quest == Some(quest)).filter_map(|d| said_for(d, base)).collect();
        fixed.into_iter().filter_map(|f| self.beside(actor, f)).collect()
    }

    /// Whom the line `info` is said to, one of the group or the player (`None`) [design: the
    /// records do not say]:
    /// - the member its own text calls by name ([`calls`]);
    /// - else, when the same one goes on speaking, whoever it spoke to;
    /// - else the player, when it says "you" ([`says_you`]) and the one before did not speak
    ///   to this speaker: then it answers nobody of the group;
    /// - else whoever spoke just before, since the player last chose;
    /// - else the player.
    ///
    /// `speaker` says it; `before` is the line before: who said it, and to whom.
    fn line_addressee(&self, actor: FormId, info: FormId, speaker: FormId, before: Option<(FormId, Option<FormId>)>) -> Option<FormId> {
        let mut group = self.talks_for(actor, info);
        if group.is_empty() {
            return None;
        }
        group.push(actor);
        let view = self.dialogue_view();
        let def = view.info(&info)?;
        let named = |text: &str| group.iter().filter(|&&m| m != speaker).filter_map(|&m| Some((calls(text, self.goes_by(m)?)?, m))).min();
        if let Some((_, m)) = def.response_order().into_iter().find_map(|r| named(&def.responses[r].text)) {
            return Some(m);
        }
        let (last, to) = before?;
        if last == speaker {
            return to;
        }
        if to != Some(speaker) && def.responses.iter().any(|r| says_you(&r.text)) {
            return None;
        }
        Some(last).filter(|l| group.contains(l))
    }

    /// The name an actor goes by, for telling two apart: a script's, else the record's that
    /// supplies its base data.
    fn goes_by(&self, r: FormId) -> Option<&str> {
        let base = self.base_data_source(r).map(|(id, _)| id).or_else(|| crate::functions::base_of(self, r))?;
        self.ref_name(r).or_else(|| self.script_name(base)).or_else(|| self.data.full_names.get(&base).map(String::as_str))
    }

    /// A line of the player's conversation starts: whose it is.
    pub(crate) fn note_line_speaker(&mut self, actor: FormId, info: FormId) {
        // The line before counts until the player has had a say.
        let before = self.dialogue.as_ref().filter(|c| c.lines > 0 && c.choices.is_empty()).map(|_| (self.line_speaker.unwrap_or(actor), self.line_to));
        self.line_speaker = self.line_speaker(actor, info);
        let speaks = self.line_speaker.unwrap_or(actor);
        let on = self.tweaks.show_line_speaker && self.dialogue.as_ref().is_some_and(|c| c.through.is_none());
        self.line_to = on.then(|| self.line_addressee(actor, info, speaks, before)).flatten();
    }

    /// Who turns to whom in the player's conversation, beyond what it does anyway (its
    /// actor to the player): with the tweak Show Who Is Speaking on, the one who speaks and
    /// the member spoken to face each other, and whoever speaks to the player, or waits for
    /// the player's choice, faces the player. Empty otherwise. Bodies only, and only what is
    /// seen: `fnv_ai::Ai::update_held` turns them and puts them back.
    pub fn talk_faces(&self) -> Vec<(FormId, FormId)> {
        let Some(c) = self.dialogue.as_ref().filter(|c| self.tweaks.show_line_speaker && c.through.is_none() && c.lines > 0) else { return Vec::new() };
        let Some(speaks) = self.shown_speaker() else { return Vec::new() };
        match self.line_to.filter(|&t| c.choices.is_empty() && t != speaks && self.present(t) && !self.is_dead(t)) {
            Some(to) => vec![(speaks, to), (to, speaks)],
            None if speaks != c.actor => vec![(speaks, FormId::PLAYER_REF)],
            None => Vec::new(),
        }
    }

    /// Who the player's conversation shows speaking: with the tweak on, the one whose line
    /// is being said, and until the next line whose line was said last, so that the choices
    /// answer whoever asked [design]; otherwise the conversation's actor. One who has died
    /// or gone since gives way to the actor. Through a talking activator nobody is there to
    /// show: the actor, as always. `None` without a conversation.
    pub fn shown_speaker(&self) -> Option<FormId> {
        let c = self.dialogue.as_ref()?;
        let other = self.line_speaker.filter(|&r| self.tweaks.show_line_speaker && c.through.is_none() && c.lines > 0 && self.present(r) && !self.is_dead(r));
        Some(other.unwrap_or(c.actor))
    }
}

/// Whether `text` speaks to somebody as "you", leaving out the notes to the voice actor in
/// braces. English only: in another language no line does, and the rest of the rule decides.
fn says_you(text: &str) -> bool {
    let mut depth = 0u32;
    let said: String = text
        .chars()
        .filter(|&c| {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => return depth == 0,
            }
            false
        })
        .collect();
    said.split(|c: char| !c.is_alphabetic()).any(|w| ["you", "your", "yours", "yourself"].iter().any(|y| w.eq_ignore_ascii_case(y)))
}

#[cfg(test)]
mod tests {
    use super::{calls, says_you};

    #[test]
    fn you_is_a_word_of_its_own_outside_the_actors_notes() {
        for text in ["Where is your hat?", "YOU!", "{Dry}As if you'd know.", "Suit yourself."] {
            assert!(says_you(text), "{text}");
        }
        for text in ["{To you}Nobody is here.", "The young ones.", "Youth.", ""] {
            assert!(!says_you(text), "{text}");
        }
    }

    #[test]
    fn a_name_between_punctuation_is_a_call() {
        for text in ["Nobody, come here.", "Yes, nobody, I know.", "Look at it, Dr. Nobody!", "Well... Doctor Nobody? If I may.", "NOBODY!", "[OURS] {Dry}Nobody. Really?", "-Nobody, wait!-", "Enough. Nobody - more.", "*Oh, you, Nobody.*", "Stop it, Nobody"] {
            assert!(calls(text, "Doctor Nobody").is_some(), "{text}");
        }
        for text in ["I agree with Nobody, as ever.", "Nobody's notes.", "It was \"Nobody,\" was it?", "\"Dr. Nobody,\" was it?", "Nobody else.", "Ask Nobody.", "Model X-Nobody, then.", "Busy, anybody?", ""] {
            assert_eq!(calls(text, "Doctor Nobody"), None, "{text}");
        }
        assert_eq!(calls("Yeah, 9, really.", "Doctor 9"), Some(6));
        assert_eq!(calls("Level X-9, 19, 9 of them.", "Doctor 9"), None);
        assert_eq!(calls("Anything.", ""), None);
        assert!(calls("Hey, Nobody!", "Nobody").is_some(), "a name of one word");
    }
}
