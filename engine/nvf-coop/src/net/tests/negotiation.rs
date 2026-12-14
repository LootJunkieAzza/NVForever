use super::*;

fn guest(hub: &Hub, n: u8) -> Session {
    Session::join_on(Box::new(hub.endpoint(addr(n))), Box::new(secret()), &[addr(1)], 0, "Guest", u64::from(n))
}

fn voice(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::Voice(_)))
}

#[test]
fn mixed_builds_share_state_and_only_send_negotiated_voice() {
    for (host_voice, guest_voice) in [(true, true), (false, true), (true, false)] {
        let hub = Hub::new();
        let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
        let mut guest = guest(&hub, 2);
        if !host_voice {
            host.offer.without_voice();
        }
        if !guest_voice {
            guest.offer.without_voice();
        }
        host.set_state(state(1.0));
        guest.set_state(state(2.0));
        let mut clock = Instant::now();
        let has_state = |events: &[Event]| events.iter().any(|e| matches!(e, Event::State { .. }));
        run(&mut [&mut host, &mut guest], &mut clock, Duration::from_millis(10), |seen| has_state(&seen[0]) && has_state(&seen[1]));
        let both = host_voice && guest_voice;
        assert_eq!(host.supports(addr(2), features::VOICE), both);
        assert_eq!(guest.supports(addr(1), features::VOICE), both);
        let before = (host.sent.borrow().clone(), guest.sent.borrow().clone());
        host.send_voice(vec![1]);
        guest.send_voice(vec![2]);
        if !both {
            assert_eq!(*host.sent.borrow(), before.0);
            assert_eq!(*guest.sent.borrow(), before.1);
        }
        host.tick(clock);
        guest.tick(clock);
        assert_eq!(voice(&host.take_events()), both);
        assert_eq!(voice(&guest.take_events()), both);
    }
}

#[test]
fn incompatible_rules_and_cores_never_allocate_a_slot() {
    for (side, reason) in [(0, Mismatch::Required(100001)), (1, Mismatch::Required(100001)), (1, Mismatch::Core)] {
        let hub = Hub::new();
        let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
        let mut guest = guest(&hub, 2);
        let offer = if side == 0 { &mut host.offer } else { &mut guest.offer };
        match reason {
            Mismatch::Required(id) => offer.require(id),
            Mismatch::Core => offer.other_core(),
        }
        let now = Instant::now();
        guest.tick(now);
        host.tick(now);
        guest.tick(now);
        assert_eq!(guest.take_events(), [Event::Incompatible(reason)]);
        assert_eq!(guest.id(), None);
        assert!(host.peers.is_empty() && host.take_events().is_empty());
    }
}

#[test]
fn late_join_cannot_downgrade_an_active_lobby() {
    let hub = Hub::new();
    let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
    let mut first = guest(&hub, 2);
    let mut late = guest(&hub, 3);
    host.offer.require(100001);
    first.offer.require(100001);
    let now = Instant::now();
    first.tick(now);
    host.tick(now);
    first.tick(now);
    assert_eq!(first.id(), Some(1));
    late.tick(now);
    host.tick(now);
    late.tick(now);
    assert_eq!(late.take_events(), [Event::Incompatible(Mismatch::Required(100001))]);
    assert_eq!(host.peers.len(), 1);
    let mut compatible = guest(&hub, 4);
    compatible.offer.require(100001);
    compatible.offer.without_voice();
    compatible.tick(now);
    host.tick(now);
    compatible.tick(now);
    assert_eq!(compatible.id(), Some(2));
    host.send_voice(vec![1]);
    first.tick(now);
    compatible.tick(now);
    assert!(voice(&first.take_events()));
    assert!(!voice(&compatible.take_events()));
}

#[test]
fn unknown_extensions_are_skipped_but_bad_lengths_count() {
    let (_, mut host, _, now) = host_with_raw_guest();
    let bad = host.bad_messages(1);
    let mut packet = encode(&Msg::Voice(VoiceFrame { player: 1, seq: 1, data: vec![1] }));
    packet[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
    host.handle(&packet, addr(2), now);
    assert_eq!(host.bad_messages(1), bad);
    assert!(host.take_events().is_empty());
    host.handle(&packet[..packet.len() - 1], addr(2), now);
    packet.push(0);
    host.handle(&packet, addr(2), now);
    packet.resize(12 + 1025, 0);
    packet[10..12].copy_from_slice(&1025u16.to_le_bytes());
    host.handle(&packet, addr(2), now);
    assert_eq!(host.bad_messages(1), bad + 3);
}

#[test]
fn a_selection_outside_the_offer_never_opens_gameplay() {
    let hub = Hub::new();
    let mut guest = guest(&hub, 2);
    guest.offer.without_voice();
    let now = Instant::now();
    let proof = secret().answer(2, Some(1));
    guest.handle(&encode(&Msg::Welcome { id: 1, proof, agreed: Offer::default() }), addr(1), now);
    guest.handle(&encode(&Msg::State { id: 0, seq: 1, state: state(1.0) }), addr(1), now);
    assert_eq!(guest.host_addr(), None);
    assert_eq!(guest.id(), None);
    assert!(guest.take_events().is_empty());
}

#[test]
fn moving_host_retries_a_lost_selection_before_resuming() {
    let (hub, _old, mut guest, now) = host_with_raw_guest();
    let mut moved = Session::host_on(Box::new(hub.endpoint(addr(3))), Box::new(secret()));
    moved.offer.without_voice();
    assert!(guest.move_host(addr(3)));
    guest.tick(now);
    moved.tick(now);
    let mut buf = [0; 1500];
    while guest.transport.recv_from(&mut buf).unwrap().is_some() {}
    assert!(guest.host_agreement.is_none());
    let later = now + HELLO_EVERY;
    guest.tick(later);
    moved.tick(later);
    guest.tick(later);
    assert!(guest.host_agreement.is_some());
    assert!(!guest.supports(addr(3), features::VOICE));
}

#[test]
fn renegotiation_pauses_senders_and_refusal_retires_peers() {
    let (hub, mut host, mut guest, now) = host_with_raw_guest();
    host.set_state(state(2.0));
    let mut clock = now;
    run(&mut [&mut host, &mut guest], &mut clock, Duration::from_millis(10), |seen| seen[1].iter().any(|e| matches!(e, Event::State { id: 0, .. })));
    guest.send_hit(hit(1));
    assert!(!guest.world.hit_copies.is_empty());
    guest.handle(&encode(&Msg::Who), addr(1), clock);
    guest.send_hit(hit(2));
    assert!(guest.world.hit_copies.is_empty());
    assert!(!guest.send_voice(vec![1]));
    let seq = guest.seq;
    assert!(guest.send_reliable(None, vec![1]));
    let resent = guest.rel.resent;
    guest.tick(clock);
    guest.tick(clock + Duration::from_secs(2));
    assert_eq!(guest.seq, seq);
    assert_eq!(guest.rel.resent, resent);
    assert!(guest.move_host(addr(3)));
    let mut replacement = Session::host_on(Box::new(hub.endpoint(addr(3))), Box::new(secret()));
    replacement.offer.other_core();
    let later = clock + Duration::from_secs(3);
    guest.tick(later);
    replacement.tick(later);
    guest.tick(later);
    let events = guest.take_events();
    assert!(events.contains(&Event::Left(0)));
    assert!(events.contains(&Event::Incompatible(Mismatch::Core)));
    assert!(guest.peers.is_empty());
    assert_eq!(guest.id(), None);
}

fn item_uses(events: &[Event]) -> Vec<crate::item_use::ItemUse> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ItemUse(u) => Some(*u),
            _ => None,
        })
        .collect()
}

#[test]
fn mixed_builds_share_state_and_only_send_negotiated_item_use() {
    use crate::item_use::use_kind;
    for (host_use, guest_use, rev_mismatch) in [(true, true, false), (false, true, false), (true, false, false), (true, true, true)] {
        let hub = Hub::new();
        let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
        let mut guest = guest(&hub, 2);
        if !host_use {
            host.offer.without_item_use();
        }
        if !guest_use {
            guest.offer.without_item_use();
        }
        if rev_mismatch {
            guest.offer.bump_revision(features::ITEM_USE);
        }
        host.set_state(state(1.0));
        guest.set_state(state(2.0));
        let mut clock = Instant::now();
        let has_state = |events: &[Event]| events.iter().any(|e| matches!(e, Event::State { .. }));
        run(&mut [&mut host, &mut guest], &mut clock, Duration::from_millis(10), |seen| has_state(&seen[0]) && has_state(&seen[1]));
        let both = host_use && guest_use && !rev_mismatch;
        assert_eq!(host.supports(addr(2), features::ITEM_USE), both);
        assert_eq!(guest.supports(addr(1), features::ITEM_USE), both);
        let before = (host.sent.borrow().clone(), guest.sent.borrow().clone());
        assert!(host.send_item_use(use_kind::EAT));
        assert!(guest.send_item_use(use_kind::DRINK));
        if !both {
            assert_eq!(*host.sent.borrow(), before.0);
            assert_eq!(*guest.sent.borrow(), before.1);
        }
        host.tick(clock);
        guest.tick(clock);
        let host_got = item_uses(&host.take_events());
        let guest_got = item_uses(&guest.take_events());
        if both {
            assert_eq!(host_got, vec![crate::item_use::ItemUse { player: 1, seq: 0, kind: use_kind::DRINK }]);
            assert_eq!(guest_got, vec![crate::item_use::ItemUse { player: 0, seq: 0, kind: use_kind::EAT }]);
        } else {
            assert!(host_got.is_empty());
            assert!(guest_got.is_empty());
        }
    }
}

#[test]
fn relay_omits_unsupported_guest_and_unsolicited_item_use_is_inert() {
    use crate::item_use::{use_kind, ItemUse};
    let hub = Hub::new();
    let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
    let mut supported = guest(&hub, 2);
    let mut unsupported = guest(&hub, 3);
    unsupported.offer.without_item_use();
    let now = Instant::now();
    supported.tick(now);
    unsupported.tick(now);
    host.tick(now);
    supported.tick(now);
    unsupported.tick(now);
    assert_eq!(supported.id(), Some(1));
    assert_eq!(unsupported.id(), Some(2));
    assert!(host.supports(addr(2), features::ITEM_USE));
    assert!(!host.supports(addr(3), features::ITEM_USE));
    assert!(supported.send_item_use(use_kind::INJECT));
    host.tick(now);
    let got = item_uses(&host.take_events());
    assert_eq!(got, vec![ItemUse { player: 1, seq: 0, kind: use_kind::INJECT }]);
    let sent_to_unsupported = host.sent.borrow().get(&addr(3)).copied();
    host.relay_item_use(got[0].player, got[0]);
    assert_eq!(host.sent.borrow().get(&addr(3)).copied(), sent_to_unsupported, "no bytes sent to unsupported guest");
    unsupported.tick(now);
    assert!(item_uses(&unsupported.take_events()).is_empty());
    // An unsolicited optional-lane packet from an unsupported peer has no effect and no penalty.
    let bad = host.bad_messages(2);
    let unsolicited = encode(&Msg::ItemUse(ItemUse { player: 2, seq: 0, kind: use_kind::EAT }));
    host.handle(&unsolicited, addr(3), now);
    assert_eq!(host.bad_messages(2), bad);
    assert!(item_uses(&host.take_events()).is_empty());
}

#[test]
fn late_join_and_renegotiation_suppress_stale_item_uses() {
    use crate::item_use::use_kind;
    let hub = Hub::new();
    let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
    host.set_state(state(1.0));
    // Host uses an item before any guest connects: nothing is queued or carried in PlayerState.
    assert!(host.send_item_use(use_kind::EAT));
    let mut late = guest(&hub, 2);
    let mut clock = Instant::now();
    run(&mut [&mut host, &mut late], &mut clock, Duration::from_millis(10), |seen| seen[1].iter().any(|e| matches!(e, Event::State { id: 0, .. })));
    assert!(item_uses(&late.take_events()).is_empty(), "late join sees no prior item use");
    // Renegotiation pauses local sends until a fresh Welcome arrives.
    late.handle(&encode(&Msg::Who), addr(1), clock);
    assert!(!late.send_item_use(use_kind::DRINK));
    clock += HELLO_EVERY;
    late.tick(clock);
    host.tick(clock);
    late.tick(clock);
    assert!(late.send_item_use(use_kind::DRINK));
    host.tick(clock);
    assert_eq!(item_uses(&host.take_events()), vec![crate::item_use::ItemUse { player: 1, seq: 0, kind: use_kind::DRINK }]);
}

fn strict_25949_decode_hello(bytes: &[u8]) -> Option<(u64, u32, u64, String, Offer)> {
    let rest = bytes.strip_prefix(&MAGIC)?;
    let (&kind, rest) = rest.split_first()?;
    if kind != 1 {
        return None;
    }
    let mut r = super::super::Reader(rest);
    let (token, lobby, proof) = (r.u64()?, r.u32()?, r.u64()?);
    let name = r.name()?;
    let offer = Offer::read(&mut r)?;
    r.0.is_empty().then_some((token, lobby, proof, name, offer))
}

#[test]
fn lan_lobby_password_preserves_hello_layout_and_negotiates_both_directions() {
    let secret_pw = "super-secret-lobby-pw";

    // 1. Old 25949aed9cb host + new #8121 guest (even with a password configured on guest):
    //    the guest's Hello must decode under the original strict r.0.is_empty() parser, so the
    //    old host does not drop Hello silently and can reply Incompatible(Required(8121)).
    let hub = Hub::new();
    let mut old_host_ep = hub.endpoint(addr(1));
    let mut new_guest = guest(&hub, 2);
    new_guest.set_password(secret_pw);
    let now = Instant::now();
    new_guest.tick(now);

    let mut buf = [0u8; 2048];
    let (len, from) = old_host_ep.recv_from(&mut buf).expect("recv").expect("guest hello packet");
    let hello_bytes = &buf[..len];
    assert!(
        !hello_bytes.windows(secret_pw.len()).any(|w| w == secret_pw.as_bytes()),
        "raw password must never appear in Hello"
    );
    let (token, _lobby, _proof, _name, guest_offer) =
        strict_25949_decode_hello(hello_bytes).expect("25949aed9cb strict Hello decoder must accept current guest Hello");

    let mut old_host_offer = Offer::default();
    old_host_offer.without_feature(features::LAN_LOBBY_PASSWORD);
    let reason = old_host_offer.select(&guest_offer).expect_err("old host without 8121 must reject new guest");
    assert_eq!(reason, Mismatch::Required(features::LAN_LOBBY_PASSWORD));
    let incompatible_proof = crate::seam::Admission::answer(&secret(), token, None);
    old_host_ep
        .send_to(&encode(&Msg::Incompatible { proof: incompatible_proof, reason }), from)
        .expect("send Incompatible");

    new_guest.tick(now);
    assert_eq!(new_guest.take_events(), [Event::Incompatible(Mismatch::Required(features::LAN_LOBBY_PASSWORD))]);
    assert_eq!(new_guest.id(), None);
    assert!(old_host_ep.recv_from(&mut buf).expect("recv").is_none(), "guest must not emit Msg::Password without challenge");

    // 2. New #8121 host + old guest without 8121 (with or without host password) or mismatched revision.
    for (host_pw, rev_mismatch) in [(true, false), (false, false), (true, true)] {
        let hub = Hub::new();
        let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
        if host_pw {
            host.set_password(secret_pw);
        }
        let mut unpatched = guest(&hub, 2);
        if rev_mismatch {
            unpatched.offer.bump_revision(features::LAN_LOBBY_PASSWORD);
        } else {
            unpatched.offer.without_feature(features::LAN_LOBBY_PASSWORD);
        }
        let now = Instant::now();
        unpatched.tick(now);
        host.tick(now);
        unpatched.tick(now);
        assert_eq!(unpatched.take_events(), [Event::Incompatible(Mismatch::Required(features::LAN_LOBBY_PASSWORD))]);
        assert_eq!(unpatched.id(), None);
        assert!(host.peers.is_empty());
    }
}

#[test]
fn lan_lobby_password_challenge_refusal_retry_and_security() {
    let secret_pw = "super-secret-lobby-pw";
    let hub = Hub::new();
    let mut host = Session::host_on(Box::new(hub.endpoint(addr(1))), Box::new(secret()));
    host.set_password(secret_pw);

    // 1. Wrong password is challenged, refused before slot allocation, and emits Event::WrongPassword.
    let mut wrong = guest(&hub, 2);
    wrong.set_password("wrong-pw");
    let mut clock = Instant::now();
    let step = Duration::from_millis(10);
    let seen = run(&mut [&mut host, &mut wrong], &mut clock, step, |seen| seen[1].contains(&Event::WrongPassword));
    assert!(!welcomed(&seen[1]));
    assert!(host.peers.is_empty());
    assert!(wrong.id().is_none());

    // Raw password never appears on the wire in Msg::Password.
    let pw_bytes = encode(&Msg::Password {
        token: 42,
        lobby: 0,
        proof: secret().hello(),
        pass: password_proof(secret_pw, 42),
        name: "Courier".into(),
        offer: Offer::default(),
    });
    assert!(!pw_bytes.windows(secret_pw.len()).any(|w| w == secret_pw.as_bytes()), "raw password must not appear on the wire");

    // 2. Retry with correct password succeeds after challenge.
    let mut right = guest(&hub, 3);
    right.set_password(secret_pw);
    run(&mut [&mut host, &mut right], &mut clock, step, |seen| welcomed(&seen[1]));
    assert!(host.supports(addr(3), features::LAN_LOBBY_PASSWORD));
    assert!(right.supports(addr(1), features::LAN_LOBBY_PASSWORD));
    assert_eq!(host.peers.len(), 1);

    // 3. Forged PasswordChallenge from rogue address is ignored without leaking Msg::Password.
    let mut idle_guest = guest(&hub, 4);
    idle_guest.set_password(secret_pw);
    idle_guest.handle(&encode(&Msg::PasswordChallenge { proof: secret().hello() ^ 1 }), addr(99), clock);
    assert!(idle_guest.take_events().is_empty());

    // 4. Unsolicited Msg::Password missing feature 8121 is rejected with Incompatible, allocating no slot.
    let mut offer_no_pw = Offer::default();
    offer_no_pw.without_feature(features::LAN_LOBBY_PASSWORD);
    let bad_pw_msg = encode(&Msg::Password {
        token: 55,
        lobby: 0,
        proof: secret().hello(),
        pass: password_proof(secret_pw, 55),
        name: "Rogue".into(),
        offer: offer_no_pw,
    });
    host.handle(&bad_pw_msg, addr(5), clock);
    assert_eq!(host.peers.len(), 1);

    // 5. Legacy NVCO Hello is ignored without allocating a slot.
    let mut legacy_hello = b"NVCO".to_vec();
    legacy_hello.extend_from_slice(&[251, 1]);
    legacy_hello.extend_from_slice(&99u64.to_le_bytes());
    host.handle(&legacy_hello, addr(6), clock);
    assert_eq!(host.peers.len(), 1);

    // 6. Host without password admits patched guest via standard Hello -> Welcome without PasswordChallenge.
    let hub_open = Hub::new();
    let mut open_host = Session::host_on(Box::new(hub_open.endpoint(addr(1))), Box::new(secret()));
    let mut open_guest = guest(&hub_open, 2);
    let open_seen = run(&mut [&mut open_host, &mut open_guest], &mut clock, step, |seen| welcomed(&seen[1]));
    assert!(welcomed(&open_seen[1]));
    assert!(!open_seen[1].contains(&Event::WrongPassword));
    assert_eq!(open_host.peers.len(), 1);
}
