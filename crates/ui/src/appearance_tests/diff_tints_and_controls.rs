use super::*;
use core::prelude::v1::test;

/// A word tint's gap from its line in OKLab lightness, signed: positive
/// where the tint is lighter.
fn lightness_gap(tint: u32, line: u32) -> f64 {
    oklab(tint)[0] - oklab(line)[0]
}

/// [`lightness_gap`] as protanopia and deuteranopia see the two colors
/// ([`colour_blind_lightness`]).
fn colour_blind_gaps(tint: u32, line: u32) -> [f64; 2] {
    let [tint, line] = [tint, line].map(colour_blind_lightness);
    [0, 1].map(|model| tint[model] - line[model])
}

/// The colors drawn on a word tint, as `roles` carry them, and `diff`.
fn on_a_word(roles: SyntaxRoles, diff: u32) -> impl Iterator<Item = u32> {
    roles.word_colors().into_iter().chain([diff])
}

/// Of the colors `roles` and `diff` draw on the word tint `on`, the
/// first that reads below its counterpart in `own` on `off`, the tint
/// drawn with More contrast off, as a message.
fn reads_worse_on_a_word(
    (roles, on): (SyntaxRoles, u32),
    (own, off): (SyntaxRoles, u32),
    diff: u32,
) -> Option<String> {
    on_a_word(roles, diff)
        .zip(on_a_word(own, diff))
        .find(|&(color, own)| contrast(color, on) < contrast(own, off))
        .map(|(color, own)| {
            format!(
                "#{color:06x} {:.3}:1 on #{on:06x}, #{own:06x} {:.3}:1 on #{off:06x}",
                contrast(color, on),
                contrast(own, off)
            )
        })
}

/// Under More contrast a word tint nearer its line in OKLab lightness
/// than [`WORD_LIGHTNESS_GAP`] lifts away from it on the side it lies,
/// in synthetic tints on a dark line. Darker than the line under light
/// text, 0.011 from it, the tint lifts darker until the gap reaches
/// 0.04 and stops there, its hue and chroma kept, its luminance contrast
/// with the line growing, and the text reading better. Lighter than the
/// line, 0.011 from it, under light text, the lift lowers the text's
/// contrast, so it stops at the last step where the raised text reads
/// at least as the text drawn off (a partial lift, 0.027), and where the
/// raised text reads no better than off, the tint drawn off stays.
#[test]
fn a_faint_word_tint_lifts_from_its_line_in_lightness() {
    let all = |color: u32| SyntaxRoles {
        keyword: color,
        string: color,
        constant: color,
        type_: color,
        function: color,
        markup: color,
        comment: color,
        removed: color,
        text: color,
    };
    let line = 0x30343a;
    let lifted = |(raised, own): (u32, u32), off: u32, diff: u32| {
        EditorHighlights::lifted_word_tint(all(raised), all(own), off, diff, line)
    };
    let hue = |color: u32| oklab(color)[2].atan2(oklab(color)[1]);
    let chroma = |color: u32| oklab(color)[1].hypot(oklab(color)[2]);

    // Darker than its line, beneath light text: the full lift.
    let (off, text, diff) = (0x1e372c, (0xb4b8be, 0xa0a4aa), 0xa0d0b0);
    assert!((-0.012..-0.01).contains(&lightness_gap(off, line)));
    let tint = lifted(text, off, diff);
    let gap = lightness_gap(tint, line);
    assert!(
        (-0.045..=-WORD_LIGHTNESS_GAP).contains(&gap),
        "#{tint:06x} {gap:+.4} from its line #{line:06x}, off #{off:06x}"
    );
    assert_eq!(lightness_lifts(off, line).last(), Some(&tint));
    assert!((hue(tint) - hue(off)).abs() < 0.05 && (chroma(tint) - chroma(off)).abs() < 0.003);
    assert!(fainter_on_its_line(tint, off, line).is_none());
    assert!(contrast(tint, line) > contrast(off, line));
    assert_eq!(
        reads_worse_on_a_word((all(text.0), tint), (all(text.1), off), diff),
        None
    );

    // Lighter than its line, between it and light text: the partial
    // lift, stopped where the raised text would read worse than off.
    let (off, diff) = (0x233d31, 0x101010);
    assert!((0.01..0.012).contains(&lightness_gap(off, line)));
    let text = (0xb4b8be, 0xaeb2b8);
    let tint = lifted(text, off, diff);
    let gap = lightness_gap(tint, line);
    assert!(
        (0.02..WORD_LIGHTNESS_GAP).contains(&gap),
        "#{tint:06x} {gap:+.4} from its line, off #{off:06x}"
    );
    assert_eq!(
        reads_worse_on_a_word((all(text.0), tint), (all(text.1), off), diff),
        None
    );
    let path = lightness_lifts(off, line);
    let next = path[path.iter().position(|&lift| lift == tint).unwrap() + 1];
    assert!(
        reads_worse_on_a_word((all(text.0), next), (all(text.1), off), diff).is_some(),
        "the step past #{tint:06x}, #{next:06x}, keeps the text"
    );
    assert!(fainter_on_its_line(tint, off, line).is_none());

    // The raised text reads no better than off: no lift keeps it.
    assert_eq!(lifted((0xb4b8be, 0xb4b8be), off, diff), off);

    // Rounding can leave a step further from the line in lightness
    // and luminance but nearer in OKLab than the tint: #1d362c, the
    // first step from #1e372c. Where text reads on that step but not
    // on the next, the lift would stop on it, nearer its line than
    // off; the step is never listed, so the tint drawn off stays.
    let (off, near, line) = (0x1e372c, 0x1d362c, 0x30343a);
    let apart = |tint: u32| oklab_distance(oklab(tint), oklab(line));
    assert!(
        lightness_gap(near, line).abs() > lightness_gap(off, line).abs()
            && contrast(near, line) > contrast(off, line)
            && apart(near) < apart(off)
    );
    // Black text reads on #1d362c at least as #000302 reads off, and
    // not on the next step.
    let (raised, own) = (0x000000, 0x000302);
    let tint = EditorHighlights::lifted_word_tint(all(raised), all(own), off, 0xffffff, line);
    assert_eq!(tint, off, "#{tint:06x}, off #{off:06x}");
    let path = lightness_lifts(off, line);
    assert!(!path.is_empty() && !path.contains(&near));
    assert!(contrast(raised, near) >= contrast(own, off));
    assert!(contrast(raised, path[0]) < contrast(own, off));
}

/// The hue difference of two colors in OKLab, in radians.
fn hue_difference(a: u32, b: u32) -> f64 {
    let hue = |color: u32| oklab(color)[2].atan2(oklab(color)[1]);
    let turn = std::f64::consts::TAU;
    ((hue(a) - hue(b) + turn / 2.).rem_euclid(turn) - turn / 2.).abs()
}

/// Where sRGB cannot hold a lifted tint's chroma at its new lightness,
/// near black and near white, the lift lowers the chroma and keeps the
/// hue: in a near-black green (#00351d on #19322d) and a near-white one
/// (#e8f4c5 on #efeedc), every step stays within 0.03 radians of the
/// tint's hue and never gains chroma beyond rounding, and the last
/// reaches the gap with its chroma lowered. Clipped to sRGB instead,
/// the steps turned up to 0.057 and 0.091 radians.
#[test]
fn a_word_tint_lift_keeps_its_hue_where_the_gamut_takes_chroma() {
    let chroma = |color: u32| oklab(color)[1].hypot(oklab(color)[2]);
    for (off, line) in [(0x00351d, 0x19322d), (0xe8f4c5, 0xefeedc)] {
        let path = lightness_lifts(off, line);
        let last = *path.last().expect("a lift");
        assert!(lightness_gap(last, line).abs() >= WORD_LIGHTNESS_GAP);
        assert!(
            chroma(last) < chroma(off) - 0.005,
            "#{last:06x} chroma {:.4}, off #{off:06x} {:.4}: the gamut binds",
            chroma(last),
            chroma(off)
        );
        for step in path {
            assert!(
                hue_difference(step, off) < 0.03 && chroma(step) <= chroma(off) + 0.0015,
                "#{step:06x} turned {:.4} from #{off:06x}, chroma {:.4} from {:.4}",
                hue_difference(step, off),
                chroma(step),
                chroma(off)
            );
        }
    }
}

/// A lift that runs out of lightness stops at the last step before
/// white: on a line #f5f3f0, from which white stands 0.035 in OKLab
/// lightness, a tint #f9f8f6 lighter than it under dark text lifts to
/// the end of its path, short of the gap, its text reading better.
#[test]
fn a_word_tint_lift_stops_where_lightness_runs_out() {
    let (off, line, text) = (0xf9f8f6, 0xf5f3f0, 0x202020);
    assert!(lightness_gap(0xffffff, line) < WORD_LIGHTNESS_GAP);
    let roles = SyntaxRoles {
        keyword: text,
        string: text,
        constant: text,
        type_: text,
        function: text,
        markup: text,
        comment: text,
        removed: text,
        text,
    };
    let tint = EditorHighlights::lifted_word_tint(roles, roles, off, text, line);
    assert_eq!(lightness_lifts(off, line).last(), Some(&tint));
    let gap = lightness_gap(tint, line);
    assert!(
        gap > lightness_gap(off, line) + 0.015 && gap < WORD_LIGHTNESS_GAP,
        "#{tint:06x} {gap:+.4} from its line, off #{off:06x}"
    );
    assert!(contrast(tint, line) > contrast(off, line));
    assert!(contrast(text, tint) > contrast(text, off));
}

/// How a highlight drawn under More contrast, `on`, marks itself on
/// `line` more faintly than `off`, the one drawn with it off, if it
/// does: by a lower luminance contrast with the line, or on the other
/// side of it in luminance. A highlight's lightness against its line is
/// the mark that survives colour-blind vision; one that stood apart
/// through saturation alone took its line's luminance (every raised word
/// tint 1.00 to 1.01:1, where the ones drawn off stand 1.08 to 1.37:1).
fn fainter_on_its_line(on: u32, off: u32, line: u32) -> Option<String> {
    let side = |tint: u32| custom::luminance(tint).total_cmp(&custom::luminance(line));
    let (ratio, off_ratio) = (contrast(on, line), contrast(off, line));
    let crossed = side(off).is_ne() && side(on) != side(off);
    (ratio < off_ratio || crossed).then(|| {
        format!(
            "#{on:06x} {ratio:.3}:1 on the line #{line:06x}, {:?} it in luminance, off \
             #{off:06x} {off_ratio:.3}:1, {:?}",
            side(on),
            side(off)
        )
    })
}

/// With More contrast on, no color reads worse on a changed word than it
/// does with More contrast off and no changed word is marked more
/// faintly, and the faintest are lifted from their lines, in every
/// palette. On the added and removed word tints the editors draw, `text`,
/// every syntax role but `removed` and the tint's diff color each read
/// at least the contrast the same role reads on the tint drawn with it
/// off; each tint stands from its line tint, in OKLab and in luminance
/// contrast, at least as far as the tint drawn off stands from the line
/// drawn off, and on the same side of it, the line moved or not, and its
/// lightness gap from the line drawn off in a protanopia and
/// deuteranopia model is no smaller than off. A tint
/// drawn off at least [`WORD_LIGHTNESS_GAP`] from its line in OKLab
/// lightness stays exactly; a nearer one stands at least that far from
/// the line drawn off, or is the last step of its lift
/// ([`lightness_lifts`]) before one on which some color would read worse
/// than off, or before lightness runs out, or has no lift, lying on one
/// side of its line in lightness and on the other in luminance. These
/// hold for every word drawn off beyond its line from the canvas
/// ([`lightness_beyond`]); a word drawn off on its line's canvas side
/// steps across the line instead, and its place is read in
/// `more_contrast_keeps_the_highlight_rules_in_every_palette`. Re-fitted
/// at 4.75:1
/// against syntax raised to 7:1, the added word tint grew heavier, and
/// the added text on it read 5.81:1 where it read 6.45:1 (Midnight);
/// held only to the readings, it drew nearer its line (Midnight's added
/// words 0.077 to 0.041 from it, removed 0.094 to 0.056); held to the
/// distance alone, it could cross to the line's other side (Midnight's
/// added words #0f1d19, darker than their line #19322d, where the tint
/// drawn off is lighter); lifted toward the canvas, Omarchy
/// flexoki-light's added word reached #f7ffdf, 1.005:1 against its
/// canvas, and held at half its line's gap from the canvas, 31 words
/// stayed on their line's canvas side.
#[gpui::test]
fn more_contrast_never_reads_worse_on_a_changed_word(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    const ROLES: [&str; 9] = [
        "keyword", "string", "constant", "type", "function", "markup", "comment", "text", "diff",
    ];
    let mut failures = Vec::new();
    let (mut lifted, mut bound, mut level, mut edged, mut kept) = (0, 0, 0, 0, 0);
    let mut crossed = 0;
    for (name, chosen) in more_contrast_palettes() {
        let [off, on] = [false, true].map(|more| {
            cx.update(|cx| {
                set_more_contrast(more, cx);
                chosen.apply(chosen.is_light(), None, cx);
                let applied = palette(cx);
                (
                    applied,
                    editor_highlights(cx),
                    applied.syntax_roles(more.then_some(chosen)),
                )
            })
        });
        let ((before, off_tints, off_roles), (after, on_tints, on_roles)) = (off, on);
        // The syntax the lift is judged under: raised on the line tints
        // as chosen, before any line moves.
        let lift_roles = chosen.with_raised_floors().syntax_roles(Some(chosen));
        for (tint, diff, (off_line, on_line), off_tint, on_tint) in [
            (
                "added",
                after.added,
                (before.added_background, after.added_background),
                off_tints.added_word,
                on_tints.added_word,
            ),
            (
                "removed",
                after.removed,
                (before.removed_background, after.removed_background),
                off_tints.removed_word,
                on_tints.removed_word,
            ),
        ] {
            // A word drawn off on its line's canvas side steps across the
            // line instead ([`EditorHighlights::crossed_word_tint`]).
            if lightness_beyond(off_tint, off_line, chosen) <= 0. {
                crossed += 1;
                continue;
            }
            let colors = |roles: SyntaxRoles| on_a_word(roles, diff);
            for ((role, was), is) in ROLES.iter().zip(colors(off_roles)).zip(colors(on_roles)) {
                let (off_ratio, on_ratio) = (contrast(was, off_tint), contrast(is, on_tint));
                if on_ratio < off_ratio {
                    failures.push(format!(
                        "{name} {role} on the {tint} word #{on_tint:06x} {on_ratio:.3}:1, \
                         off #{off_tint:06x} {off_ratio:.3}:1"
                    ));
                }
            }
            let gap = |tint: u32| lightness_gap(tint, off_line).abs();
            if gap(off_tint) >= WORD_LIGHTNESS_GAP {
                if on_tint != off_tint {
                    failures.push(format!(
                        "{name} {tint} word #{on_tint:06x}, off #{off_tint:06x} {:.4} from \
                         its line in lightness",
                        gap(off_tint)
                    ));
                }
                kept += 1;
            } else if gap(on_tint) >= WORD_LIGHTNESS_GAP {
                lifted += 1;
            } else {
                // Short of the gap, the next step of the lift would read
                // some color worse than off; or the tint has no lift: it lies on one
                // side of its line in lightness and on the other in
                // luminance, so any step away in lightness would near the
                // line in luminance or cross it; or the lift ran out of
                // lightness, white or black on its side standing nearer
                // the line than the gap.
                let path = lightness_lifts(off_tint, off_line);
                let next = match path.iter().position(|&lift| lift == on_tint) {
                    Some(at) => path.get(at + 1),
                    None => path.first().filter(|_| on_tint == off_tint),
                };
                let disagrees = lightness_gap(off_tint, off_line).signum()
                    != (luminance(off_tint) - luminance(off_line)).signum();
                let edge = if lightness_gap(off_tint, off_line) > 0. {
                    0xffffff
                } else {
                    0x000000
                };
                let ran_out = path.last() == Some(&on_tint) && gap(edge) < WORD_LIGHTNESS_GAP;
                match next {
                    Some(&next)
                        if reads_worse_on_a_word(
                            (lift_roles, next),
                            (off_roles, off_tint),
                            diff,
                        )
                        .is_some() =>
                    {
                        bound += 1;
                    }
                    None if path.is_empty() && on_tint == off_tint && disagrees => {
                        level += 1;
                    }
                    None if ran_out => edged += 1,
                    _ => failures.push(format!(
                        "{name} {tint} word #{on_tint:06x} {:.4} from its line #{off_line:06x} \
                         in lightness, off #{off_tint:06x} {:.4}, short of the gap, not \
                         where the text binds and not at the end of lightness (next step \
                         {next:x?})",
                        gap(on_tint),
                        gap(off_tint)
                    )),
                }
            }
            let apart = |tint: u32, line: u32| oklab_distance(oklab(tint), oklab(line));
            if apart(on_tint, on_line) < apart(off_tint, off_line) {
                failures.push(format!(
                    "{name} {tint} word #{on_tint:06x} {:.3} from its line #{on_line:06x}, \
                     off #{off_tint:06x} {:.3} from #{off_line:06x}",
                    apart(on_tint, on_line),
                    apart(off_tint, off_line)
                ));
            }
            let side = |tint: u32, line: u32| oklab(tint)[0].total_cmp(&oklab(line)[0]);
            if side(on_tint, on_line) != side(off_tint, off_line) {
                failures.push(format!(
                    "{name} {tint} word #{on_tint:06x} {:?} its line #{on_line:06x} in \
                     lightness, off #{off_tint:06x} {:?} #{off_line:06x}",
                    side(on_tint, on_line),
                    side(off_tint, off_line)
                ));
            }
            let luminance_side = |tint: u32, line: u32| luminance(tint).total_cmp(&luminance(line));
            let off_side = luminance_side(off_tint, off_line);
            if contrast(on_tint, on_line) < contrast(off_tint, off_line)
                || (off_side.is_ne() && luminance_side(on_tint, on_line) != off_side)
            {
                failures.push(format!(
                    "{name} {tint} word #{on_tint:06x} {:.3}:1 on its line #{on_line:06x}, \
                     {:?} it in luminance, off #{off_tint:06x} {:.3}:1 on #{off_line:06x}, \
                     {off_side:?}",
                    contrast(on_tint, on_line),
                    luminance_side(on_tint, on_line),
                    contrast(off_tint, off_line)
                ));
            }
            // The lift's own gap in colour-blind vision, from the line
            // drawn off; a moved line is held to normal vision.
            let seen = colour_blind_gaps(on_tint, off_line)
                .into_iter()
                .zip(colour_blind_gaps(off_tint, off_line));
            for (vision, (on, off)) in ["protanopia", "deuteranopia"].into_iter().zip(seen) {
                if on.abs() < off.abs() {
                    failures.push(format!(
                        "{name} {tint} word #{on_tint:06x} {on:+.4} from its line in \
                         {vision}, off #{off_tint:06x} {off:+.4}"
                    ));
                }
            }
        }
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Every case a palette reaches is reached: tints kept, stopped where
    // the text binds, with no lift, and stepped across their lines. No
    // palette's word drawn off beyond its line lifts to the gap or to
    // the end of lightness (every lift that reached the gap went toward
    // the canvas); `a_faint_word_tint_lifts_from_its_line_in_lightness`
    // and `a_word_tint_lift_stops_where_lightness_runs_out` read those.
    assert!(
        kept > 0 && bound > 0 && level > 0 && crossed > 0,
        "word tints kept {kept}, lifted {lifted}, at the text's bound {bound}, with no lift \
         {level}, at the end of lightness {edged}, stepped across {crossed}"
    );
}

/// Of the colors drawn on a diff side's line and word tints under More
/// contrast, `after` with `on_roles`, the first that reads below the same
/// color drawn with More contrast off, `before` with `off_roles`, as a
/// message: on the line `text`, every syntax role, the side's diff color,
/// secondary text and line numbers; on the word `text`, every role but
/// `removed` and the diff color.
fn diff_side_reads_worse(
    (after, on_roles, on_line, on_word): (Palette, SyntaxRoles, u32, u32),
    (before, off_roles, off_line, off_word): (Palette, SyntaxRoles, u32, u32),
    diff: u32,
) -> Option<String> {
    let on_line_colors = |palette: Palette, roles: SyntaxRoles| {
        roles
            .colors()
            .into_iter()
            .chain([diff, palette.muted, palette.line_number])
    };
    let line = on_line_colors(after, on_roles)
        .zip(on_line_colors(before, off_roles))
        .map(|pair| (pair, (on_line, off_line)));
    let word = on_a_word(on_roles, diff)
        .zip(on_a_word(off_roles, diff))
        .map(|pair| (pair, (on_word, off_word)));
    line.chain(word)
        .find(|&((is, was), (on, off))| contrast(is, on) < contrast(was, off))
        .map(|((is, was), (on, off))| {
            format!(
                "#{is:06x} {:.3}:1 on #{on:06x}, off #{was:06x} {:.3}:1 on #{off:06x}",
                contrast(is, on),
                contrast(was, off)
            )
        })
}

/// Why `rule` is not the rule a changed word whose tint is `word` draws
/// for the diff colour `diff` in a light or dark palette
/// ([`EditorHighlights::word_rule`]), or `None` where it is: it reads
/// [`MORE_CONTRAST_EDGE`] on the tint, it is `diff` where `diff` already
/// reads so, and otherwise it is one of 256 even steps from `diff`
/// toward black in a light palette or white in a dark one, the step
/// before it reading under 3:1.
fn word_rule_misses(light: bool, diff: u32, word: u32, rule: u32) -> Option<String> {
    let (ratio, diff_ratio) = (contrast(rule, word), contrast(diff, word));
    if ratio < MORE_CONTRAST_EDGE {
        return Some(format!(
            "#{rule:06x} reads {ratio:.3}:1 on its word #{word:06x}"
        ));
    }
    if diff_ratio >= MORE_CONTRAST_EDGE {
        return (rule != diff).then(|| {
            format!(
                "#{rule:06x} leaves its diff colour #{diff:06x}, which reads \
                 {diff_ratio:.3}:1 on its word #{word:06x}"
            )
        });
    }
    let extreme = if light { 0x000000 } else { 0xffffff };
    let step = |k: u32| {
        [16, 8, 0].into_iter().fold(0, |color, shift| {
            let (from, to) = ((diff >> shift) & 0xff, (extreme >> shift) & 0xff);
            color | (((from * (256 - k) + to * k) / 256) << shift)
        })
    };
    let first = (1..=256)
        .find(|&k| step(k) == rule)
        .is_some_and(|k| contrast(step(k - 1), word) < MORE_CONTRAST_EDGE);
    (!first).then(|| {
        format!(
            "#{rule:06x} is not the first step from #{diff:06x} toward #{extreme:06x} that \
             reads 3:1 on its word #{word:06x}"
        )
    })
}

/// Under More contrast every changed word, in every palette and on both
/// sides, draws a rule along its highlight box's bottom edge
/// ([`EditorHighlights::word_rule`]) that reads [`MORE_CONTRAST_EDGE`]
/// on the word's tint as applied, its side's diff colour where that
/// already reads so ([`word_rule_misses`]). Off, no word draws one, so the
/// decorations are those drawn before the rule existed. Every shipped
/// palette's diff colours read 3:1 on their word tints, which are fitted
/// for them as text (the least, Kanagawa Wave's removed `#ff5d62` on
/// `#5c0c1c`, 4.59:1, measured on 2026-11-05), so each draws its diff
/// colour; `a_word_rule_steps_from_a_diff_colour_under_three_to_one`
/// reads the step where one would not.
#[gpui::test]
fn more_contrast_rules_every_changed_word_at_three_to_one(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    for (name, chosen) in more_contrast_palettes() {
        let off = cx.update(|cx| {
            set_more_contrast(false, cx);
            chosen.apply(chosen.is_light(), None, cx);
            editor_highlights(cx)
        });
        if off.added_rule.is_some() || off.removed_rule.is_some() {
            failures.push(format!(
                "{name} rules a changed word with More contrast off"
            ));
        }
        let (applied, on) = cx.update(|cx| {
            set_more_contrast(true, cx);
            chosen.apply(chosen.is_light(), None, cx);
            (palette(cx), editor_highlights(cx))
        });
        for (side, diff, word, rule) in [
            ("added", applied.added, on.added_word, on.added_rule),
            ("removed", applied.removed, on.removed_word, on.removed_rule),
        ] {
            match rule {
                None => failures.push(format!("{name}'s {side} word draws no rule")),
                Some(rule) => failures.extend(
                    word_rule_misses(applied.is_light(), diff, word, rule)
                        .map(|miss| format!("{name}'s {side} rule {miss}")),
                ),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A diff colour that reads under 3:1 on its word's tint gives the rule
/// the first of 256 steps from it toward white in a dark palette or black
/// in a light one that reads 3:1 there, and one that reads 3:1 is kept.
/// No shipped palette has such a pair, so these are made: Midnight's
/// removed word tint under a dim rose, and Daylight's added word tint
/// under a pale green.
#[test]
fn a_word_rule_steps_from_a_diff_colour_under_three_to_one() {
    for (choice, diff, word) in [
        (ThemeChoice::Midnight, 0x8a4a5c, 0x5f3241),
        (ThemeChoice::Midnight, 0xff95a8, 0x5f3241),
        (ThemeChoice::Daylight, 0x9fd8a8, 0xd6f5da),
        (ThemeChoice::Daylight, 0x1a7f37, 0xd6f5da),
    ] {
        let palette = choice.palette();
        let rule = EditorHighlights::word_rule(palette, diff, word);
        assert_eq!(
            word_rule_misses(palette.is_light(), diff, word, rule),
            None,
            "{choice:?}: #{diff:06x} on #{word:06x}"
        );
        assert_eq!(
            rule == diff,
            contrast(diff, word) >= MORE_CONTRAST_EDGE,
            "{choice:?}: #{diff:06x} on #{word:06x} moves only where it misses 3:1"
        );
    }
}

/// Under More contrast a changed word that cannot stand
/// [`WORD_LIGHTNESS_GAP`] from its line in OKLab lightness moves its line
/// instead, in every palette ([`Palette::more_contrast_fit`]). A side
/// whose word is drawn off on its line's canvas side keeps its line, and
/// its word steps across it (read in
/// `more_contrast_keeps_the_highlight_rules_in_every_palette`). On every
/// other side the line moves for the word's lift
/// ([`EditorHighlights::lifted_word_tint`]), which is the word drawn, or
/// where it does not stand beyond the moved line, steps across it too. A
/// side whose lift stands that far from the line drawn off keeps that
/// line. Every
/// other side stands that far from its moved line, or has its line at a
/// bound: the next step of its move ([`line_moves`]) would stand nearer
/// the selection or Find's matches drawn off than they allow, narrow the
/// word's lightness gap in a protanopia or deuteranopia model, or read
/// some color on the diff's lines or words worse than off; or the move
/// ended at the line's 0.04 from the canvas, or has no step, the line
/// standing within 0.04 of the canvas on the side it would move toward,
/// or the word lying on one side of it in lightness and the other in
/// luminance. On every side every color drawn on line and the word the
/// line moves for reads at least as off (the word's own place is read in
/// `more_contrast_never_reads_worse_on_a_changed_word`). A moved line
/// stands 0.04 from the canvas in lightness, or no nearer than off, the
/// selection and Find's current match drawn off stand 0.04 from it, or as
/// far as from the line drawn off, the word stands from it in a
/// protanopia and a deuteranopia model at least as far as from the line
/// drawn off, and secondary text and line numbers read 7:1 on it, or as
/// `text` does.
#[gpui::test]
fn more_contrast_moves_a_line_its_word_cannot_stand_apart_from(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    let (mut full, mut floored, mut within, mut text_bound, mut apart_bound, mut level) =
        (0, 0, 0, 0, 0, 0);
    let (mut colour_blind_bound, mut kept_by_crossing) = (0, 0);
    for (name, chosen) in more_contrast_palettes() {
        let [off, on] = [false, true].map(|more| {
            cx.update(|cx| {
                set_more_contrast(more, cx);
                chosen.apply(chosen.is_light(), None, cx);
                let applied = palette(cx);
                (
                    applied,
                    editor_highlights(cx),
                    applied.syntax_roles(more.then_some(chosen)),
                )
            })
        });
        let ((before, off_tints, off_roles), (after, on_tints, on_roles)) = (off, on);
        let canvas = oklab(chosen.canvas)[0];
        let from_canvas = |color: u32| (oklab(color)[0] - canvas).abs();
        let off_words = [off_tints.added_word, off_tints.removed_word];
        let on_words = [on_tints.added_word, on_tints.removed_word];
        let sides = [
            (
                "added",
                chosen.added,
                (before.added_background, after.added_background),
            ),
            (
                "removed",
                chosen.removed,
                (before.removed_background, after.removed_background),
            ),
        ];
        let fit_words = words_lines_move_for(chosen);
        let crossing =
            [0, 1].map(|index| lightness_beyond(off_words[index], sides[index].2.0, chosen) <= 0.);
        let gap = |word: u32, line: u32| lightness_gap(word, line).abs();
        let drawn = |palette: Palette, roles: SyntaxRoles, line: u32, word: u32| {
            (palette, roles, line, word)
        };
        // The bound a step of side `index`'s move fails, if any: the
        // highlights' distance, the word's colour-blind gaps or a color
        // on the diff's lines and words reading worse than off, measured
        // as the fit measures it, the added line moving beside the
        // removed line drawn off.
        let failing_bound = |index: usize, step: u32| -> Option<&'static str> {
            let off_line = sides[index].2.0;
            let off_line_lab = oklab(off_line);
            let nearer = [off_tints.selection, off_tints.find_current]
                .into_iter()
                .any(|highlight| {
                    let highlight = oklab(highlight);
                    oklab_distance(highlight, oklab(step))
                        < HIGHLIGHT_DISTANCE.min(oklab_distance(highlight, off_line_lab))
                });
            let narrows = colour_blind_gaps(fit_words[index], step)
                .into_iter()
                .zip(colour_blind_gaps(fit_words[index], off_line))
                .any(|(moved, off)| moved.abs() < off.abs());
            let mut lines = [after.added_background, after.removed_background];
            if index == 0 {
                lines[1] = before.removed_background;
            }
            lines[index] = step;
            let candidate = Palette {
                added_background: lines[0],
                removed_background: lines[1],
                ..chosen
            }
            .with_raised_floors();
            let roles = candidate.syntax_roles(Some(chosen));
            let worse = || {
                sides.iter().enumerate().any(|(at, &(_, diff, (off, _)))| {
                    diff_side_reads_worse(
                        drawn(candidate, roles, lines[at], fit_words[at]),
                        drawn(before, off_roles, off, off_words[at]),
                        diff,
                    )
                    .is_some()
                })
            };
            if nearer {
                Some("highlights")
            } else if narrows {
                Some("colour-blind")
            } else if worse() {
                Some("text")
            } else {
                None
            }
        };
        for (index, &(side, diff, (off_line, on_line))) in sides.iter().enumerate() {
            let (off_word, on_word) = (off_words[index], fit_words[index]);
            if let Some(worse) = diff_side_reads_worse(
                drawn(after, on_roles, on_line, on_word),
                drawn(before, off_roles, off_line, off_word),
                diff,
            ) {
                failures.push(format!("{name} {side}: {worse}"));
            }
            if crossing[index] {
                if on_line != off_line {
                    failures.push(format!(
                        "{name} {side} line #{off_line:06x} moved to #{on_line:06x} for a \
                         word on its canvas side #{off_word:06x}"
                    ));
                }
                kept_by_crossing += 1;
                continue;
            }
            // The word drawn is the lift, or steps across a line it does
            // not stand beyond.
            let drawn_word = on_words[index];
            if drawn_word != on_word && stands_beyond(on_word, on_line, chosen) {
                failures.push(format!(
                    "{name} {side} word #{drawn_word:06x}, its lift #{on_word:06x} stands \
                     beyond its line #{on_line:06x}"
                ));
            }
            if gap(on_word, off_line) >= WORD_LIGHTNESS_GAP && on_line != off_line {
                failures.push(format!(
                    "{name} {side} line #{off_line:06x} moved to #{on_line:06x}, its word \
                     #{on_word:06x} {:.4} from it",
                    gap(on_word, off_line)
                ));
            }
            if on_line != off_line {
                if from_canvas(on_line) < WORD_LIGHTNESS_GAP.min(from_canvas(off_line)) {
                    failures.push(format!(
                        "{name} {side} line #{on_line:06x} {:.4} from the canvas, off \
                         #{off_line:06x} {:.4}",
                        from_canvas(on_line),
                        from_canvas(off_line)
                    ));
                }
                for (highlight, color) in [
                    ("selection", off_tints.selection),
                    ("current Find match", off_tints.find_current),
                ] {
                    let apart = |line: u32| oklab_distance(oklab(color), oklab(line));
                    if apart(on_line) < HIGHLIGHT_DISTANCE.min(apart(off_line)) {
                        failures.push(format!(
                            "{name} {side} line #{on_line:06x} {:.4} from the {highlight} \
                             drawn off #{color:06x}, off #{off_line:06x} {:.4}",
                            apart(on_line),
                            apart(off_line)
                        ));
                    }
                }
                let seen = colour_blind_gaps(on_word, on_line)
                    .into_iter()
                    .zip(colour_blind_gaps(on_word, off_line));
                for (vision, (on, off)) in ["protanopia", "deuteranopia"].into_iter().zip(seen) {
                    if on.abs() < off.abs() {
                        failures.push(format!(
                            "{name} {side} word #{on_word:06x} {on:+.4} from its moved line \
                             #{on_line:06x} in {vision}, {off:+.4} from #{off_line:06x}"
                        ));
                    }
                }
                let floor = MORE_CONTRAST_TEXT.min(contrast(after.text, on_line));
                for (token, color) in [("muted", after.muted), ("line_number", after.line_number)] {
                    if contrast(color, on_line) < floor {
                        failures.push(format!(
                            "{name} {token} #{color:06x} {:.3}:1 on the moved {side} line \
                             #{on_line:06x}, needs {floor:.3}",
                            contrast(color, on_line)
                        ));
                    }
                }
            }
            let moves = line_moves(off_line, on_word, (off_word, off_line), chosen.canvas);
            // No step up to the line drawn fails a bound: the move never
            // passes a step that would, even where a later one would not.
            if let Some(at) = moves.iter().position(|&line| line == on_line) {
                for &step in &moves[..=at] {
                    if let Some(bound) = failing_bound(index, step) {
                        failures.push(format!(
                            "{name} {side} line #{on_line:06x} passed #{step:06x}, which \
                             fails the {bound} bound"
                        ));
                    }
                }
            }
            if gap(on_word, on_line) >= WORD_LIGHTNESS_GAP {
                full += usize::from(on_line != off_line);
                continue;
            }
            let next = match moves.iter().position(|&line| line == on_line) {
                Some(at) => moves.get(at + 1).copied(),
                None if on_line == off_line => moves.first().copied(),
                None => {
                    failures.push(format!(
                        "{name} {side} line #{on_line:06x} is no step of its move {moves:x?}"
                    ));
                    continue;
                }
            };
            let disagrees = lightness_gap(on_word, off_line).signum()
                != (luminance(on_word) - luminance(off_line)).signum();
            let toward_canvas = (oklab(off_line)[0] - oklab(on_word)[0]).signum()
                == (canvas - oklab(off_line)[0]).signum();
            match next {
                Some(next) => match failing_bound(index, next) {
                    Some("highlights") => apart_bound += 1,
                    Some("colour-blind") => colour_blind_bound += 1,
                    Some(_) => text_bound += 1,
                    None => failures.push(format!(
                        "{name} {side} line #{on_line:06x} stopped short of #{next:06x}, its \
                         word #{on_word:06x} {:.4} from it, where every bound holds",
                        gap(on_word, on_line)
                    )),
                },
                None if moves.is_empty() && disagrees => level += 1,
                None if moves.is_empty()
                    && toward_canvas
                    && from_canvas(off_line) < WORD_LIGHTNESS_GAP =>
                {
                    within += 1;
                }
                // The move ended at the canvas floor: the line stands
                // within a step and its rounding of 0.04 from the canvas.
                None if toward_canvas && from_canvas(on_line) < WORD_LIGHTNESS_GAP + 0.004 => {
                    floored += 1;
                }
                None => failures.push(format!(
                    "{name} {side} line #{on_line:06x}, its word #{on_word:06x} {:.4} from \
                     it, ended its move {moves:x?} at no bound",
                    gap(on_word, on_line)
                )),
            }
        }
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Each bound is reached by a built-in palette but the selection's,
    // which the Omarchy palettes and a synthetic case reach
    // (`a_moved_line_stops_at_its_bounds`), and the text's: a line moves
    // away from its word, toward the canvas, where its text reads better,
    // and the text stopped only lines that would move toward it, for
    // words on their canvas side, which keep their lines now. The
    // colour-blind gaps stop One Dark's and Dracula's removed lines.
    assert!(
        full > 0
            && floored > 0
            && within > 0
            && colour_blind_bound > 0
            && level > 0
            && kept_by_crossing > 0,
        "lines moved to the gap {full}, at the canvas floor {floored}, within it {within}, \
         at the text's bound {text_bound}, the highlights' {apart_bound}, the colour-blind \
         gaps' {colour_blind_bound}, with no move {level}, kept for a word that steps \
         across {kept_by_crossing}"
    );
}

/// The diff tints [`Palette::more_contrast_fit`] decides for a palette,
/// with the editor highlights drawn off: the adjusted palette, the word
/// tints under More contrast and those drawn off, added then removed.
fn diff_tints(chosen: Palette) -> (Palette, [u32; 2], [u32; 2]) {
    let (adjusted, fit) = chosen.more_contrast_fit();
    let off = EditorHighlights::fit(chosen, chosen.syntax_roles(None), None);
    (adjusted, fit.words, [off.added_word, off.removed_word])
}

/// The word tints [`Palette::more_contrast_fit`] moves `chosen`'s line
/// tints for, added then removed: each drawn with More contrast off
/// beyond its line from the canvas lifted
/// ([`EditorHighlights::lifted_word_tint`]), and one on its line's
/// canvas side as drawn off, since it steps across its line afterward.
fn words_lines_move_for(chosen: Palette) -> [u32; 2] {
    let (_, _, off) = diff_tints(chosen);
    let roles = chosen.with_raised_floors().syntax_roles(Some(chosen));
    let own = chosen.syntax_roles(None);
    [
        (chosen.added, chosen.added_background),
        (chosen.removed, chosen.removed_background),
    ]
    .into_iter()
    .zip(off)
    .map(|((diff, line), off)| {
        if lightness_beyond(off, line, chosen) > 0. {
            EditorHighlights::lifted_word_tint(roles, own, off, diff, line)
        } else {
            off
        }
    })
    .collect::<Vec<_>>()
    .try_into()
    .expect("two sides")
}

/// Whether the text rule keeps a word that steps across `line` short of
/// [`HIGHLIGHT_LIGHTNESS_GAP`] beyond it: in each hue
/// [`EditorHighlights::crossed_word_tint`] steps in, the seed's of `diff`
/// on `line`, halfway to `diff`'s and `diff`'s own, the first step that
/// stands [`HIGHLIGHT_DISTANCE`] from the line and the gap beyond it
/// reads some color in `colors` under the text rule, or there is none.
fn the_gap_cannot_read(colors: &[u32], diff: u32, line: u32, chosen: Palette) -> bool {
    let seed = EditorHighlights::word_seed(diff, line);
    [seed, mix(seed, diff, 128), diff].into_iter().all(|hue| {
        beyond_line(hue, line, chosen)
            .into_iter()
            .find(|&step| {
                lightness_beyond(step, line, chosen) >= HIGHLIGHT_LIGHTNESS_GAP
                    && oklab_distance(oklab(step), oklab(line)) >= HIGHLIGHT_DISTANCE
            })
            .is_none_or(|step| {
                colors
                    .iter()
                    .any(|&color| contrast(color, step) < LABEL_RULE)
            })
    })
}

/// A color's OKLab lightness gap from `palette`'s canvas.
fn from_canvas(palette: Palette, color: u32) -> f64 {
    (oklab(color)[0] - oklab(palette.canvas)[0]).abs()
}

/// Under More contrast a word tint drawn off on its line's canvas side
/// never lifts toward the canvas: its line keeps its tint and the word
/// steps across it ([`EditorHighlights::crossed_word_tint`]), in
/// built-in palettes. It stands beyond the line from the canvas, at least
/// [`HIGHLIGHT_DISTANCE`] from it and [`HIGHLIGHT_LIGHTNESS_GAP`] beyond
/// it in lightness, and every color drawn on it as text reads the text
/// rule; One Dark's added word stops short of the gap, beyond its line,
/// since at the gap its raised keyword would read 4.39:1, under the text
/// rule (Kanagawa Lotus's removed word stopped short too, its strings
/// 4.49:1 at the gap, until its text darkened on 2026-11-05). It is the
/// furthest such step in its row of steps ([`beyond_line`]): the next
/// step in the row reads some color below the rule the word keeps, or
/// the row ends there (Solarized Dark's added `#214514`, One Dark's added
/// `#2f491d`, Kanagawa Lotus's removed `#f7bea6`, where it drew `#ffbdb4`
/// 0.018 beyond its line). One Dark's added word, drawn off darker than its line, once
/// lifted toward the canvas and stopped at half its line's gap from it
/// (#253b23), still on the canvas side; Rosé Pine Dawn's removed word,
/// drawn off 0.001 from its canvas, kept the tint drawn off; Braden's
/// removed word (#fcf6f7 on #f9e5eb), lighter than its canvas, lifted
/// away from it, past the canvas from its line. Solarized Dark's added
/// word, held to the distance from its line alone, stepped across
/// through its seed's chroma to #2d3500, 0.0004 beyond its line in
/// lightness.
#[test]
fn a_word_on_its_lines_canvas_side_steps_across_it() {
    for (case, theme, side, at_gap, pinned) in [
        (
            "One Dark added",
            ThemeChoice::OneDark,
            0,
            false,
            Some(0x2f491d),
        ),
        (
            "Rosé Pine Dawn removed",
            ThemeChoice::RosePineDawn,
            1,
            true,
            None,
        ),
        ("Braden removed", ThemeChoice::Daylight, 1, true, None),
        (
            "Solarized Dark added",
            ThemeChoice::SolarizedDark,
            0,
            true,
            Some(0x214514),
        ),
        (
            "Kanagawa Lotus removed",
            ThemeChoice::KanagawaLotus,
            1,
            true,
            Some(0xf7bea6),
        ),
    ] {
        let chosen = theme.palette();
        let (adjusted, words, off) = diff_tints(chosen);
        let roles = adjusted.syntax_roles(Some(chosen));
        let ((diff, line, moved), patch) = if side == 0 {
            (
                (
                    chosen.added,
                    chosen.added_background,
                    adjusted.added_background,
                ),
                roles.string,
            )
        } else {
            (
                (
                    chosen.removed,
                    chosen.removed_background,
                    adjusted.removed_background,
                ),
                roles.removed,
            )
        };
        let word = words[side];
        assert!(
            lightness_beyond(off[side], line, chosen) < 0.,
            "{case}: #{:06x} drawn off on its line's canvas side",
            off[side]
        );
        assert_eq!(moved, line, "{case}: the line keeps its tint");
        assert_eq!(
            word,
            EditorHighlights::crossed_word_tint(roles, [diff, patch], (line, off[side]), chosen),
            "{case}: the word steps across"
        );
        let beyond = lightness_beyond(word, line, chosen);
        let apart = oklab_distance(oklab(word), oklab(line));
        let colors: Vec<u32> = roles.word_colors().into_iter().chain([patch]).collect();
        assert!(
            beyond > 0. && apart >= HIGHLIGHT_DISTANCE,
            "{case}: #{word:06x} {beyond:+.4} beyond its line #{line:06x}, {apart:.4} from it"
        );
        assert_eq!(
            beyond >= HIGHLIGHT_LIGHTNESS_GAP,
            at_gap,
            "{case}: #{word:06x} {beyond:+.4} beyond its line"
        );
        assert_eq!(
            the_gap_cannot_read(&colors, diff, line, chosen),
            !at_gap,
            "{case}: whether the text rule keeps the word short of the gap"
        );
        for &color in &colors {
            assert!(
                contrast(color, word) >= LABEL_RULE,
                "{case}: #{color:06x} {:.3}:1 on #{word:06x}",
                contrast(color, word)
            );
        }
        if let Some(pinned) = pinned {
            assert_eq!(word, pinned, "{case}: #{word:06x}, not #{pinned:06x}");
        }
        // The furthest step: the next one in the word's row reads some
        // color below the rule the word keeps, or the row ends.
        let seed = EditorHighlights::word_seed(diff, line);
        let rows = [seed, mix(seed, diff, 128), diff].map(|hue| beyond_line(hue, line, chosen));
        let (row, at) = rows
            .iter()
            .find_map(|row| {
                row.iter()
                    .position(|&step| step == word)
                    .map(|at| (row, at))
            })
            .unwrap_or_else(|| panic!("{case}: #{word:06x} is a step beyond its line"));
        let keeps = |step: u32, rule: f64| {
            colors
                .iter()
                .all(|&color| contrast(color, step) >= drawn_target(color, &[line], rule))
        };
        let rule = [MORE_CONTRAST_TEXT, LABEL_RULE + LABEL_MARGIN, LABEL_RULE]
            .into_iter()
            .find(|&rule| keeps(word, rule))
            .unwrap_or_else(|| panic!("{case}: #{word:06x} reads the text rule"));
        if let Some(&next) = row.get(at + 1) {
            assert!(
                !keeps(next, rule),
                "{case}: the next step #{next:06x} beyond #{word:06x} also reads {rule}:1"
            );
        }
    }
}

/// Under More contrast a word drawn off on its line's canvas side keeps
/// its tint drawn off where no step beyond its line both reads the text
/// rule and stands [`HIGHLIGHT_DISTANCE`] from it: a custom theme on
/// Midnight whose added lines are pale, `#607372`, so the text on a word
/// stepped across them reads under 4.5:1 by the step that stands apart.
/// The nearest step that stood apart, `#588177`, broke the text floor.
#[test]
fn a_crossed_word_with_no_readable_step_keeps_its_tint_drawn_off() {
    let mut custom = CustomTheme::from_base(1, "Pale lines", ThemeChoice::Midnight);
    custom.palette.set(TokenKind::AddedBackground, 0x607372);
    let chosen = custom.palette;
    let (adjusted, words, off) = diff_tints(chosen);
    let roles = adjusted.syntax_roles(Some(chosen));
    let (diff, line) = (chosen.added, chosen.added_background);
    assert!(
        lightness_beyond(off[0], line, chosen) < 0.,
        "#{:06x} drawn off on its line's canvas side",
        off[0]
    );
    assert_eq!(adjusted.added_background, line, "the line keeps its tint");
    let colors: Vec<u32> = roles
        .word_colors()
        .into_iter()
        .chain([roles.string])
        .collect();
    // Along each row the word steps in, every step that stands apart
    // reads some color under the text rule.
    let seed = EditorHighlights::word_seed(diff, line);
    for hue in [seed, mix(seed, diff, 128), diff] {
        for step in beyond_line(hue, line, chosen) {
            assert!(
                oklab_distance(oklab(step), oklab(line)) < HIGHLIGHT_DISTANCE
                    || colors
                        .iter()
                        .any(|&color| contrast(color, step) < LABEL_RULE),
                "#{step:06x} reads and stands apart"
            );
        }
    }
    assert_eq!(words[0], off[0], "#{:06x}, not #{:06x}", words[0], off[0]);
    for &color in &colors {
        assert!(
            contrast(color, words[0]) >= LABEL_RULE,
            "#{color:06x} {:.3}:1 on #{:06x}",
            contrast(color, words[0]),
            words[0]
        );
    }
}

/// Under More contrast a word that cannot lift moves its line, in
/// built-in palettes. Tokyo Night's added word lies between its line and
/// the text, 0.013 from the line, so no step of a lift keeps the text;
/// the line, 0.089 from the canvas, moves away from the word to the first
/// step at the gap, its hue kept, and the word keeps the tint drawn off.
/// The text reads better on it, and where a line tint binds secondary
/// text and line numbers, as with a darker selected row, they are fitted
/// on the moved line. Solarized Light's added line, 0.047 from its
/// canvas, has less room than its word needs: it stops at the last step
/// that stands 0.04 from the canvas, short of the gap.
#[test]
fn a_word_that_cannot_lift_moves_its_line_to_the_gap() {
    let gap = |word: u32, line: u32| lightness_gap(word, line).abs();
    let chosen = ThemeChoice::TokyoNight.palette();
    let (adjusted, words, off) = diff_tints(chosen);
    let (line, moved, word) = (chosen.added_background, adjusted.added_background, words[0]);
    assert_eq!(
        word, off[0],
        "Tokyo Night's added word keeps the tint drawn off"
    );
    assert!(gap(word, line) < 0.02);
    assert!(
        gap(word, moved) >= WORD_LIGHTNESS_GAP,
        "#{moved:06x} {:.4} from #{word:06x}",
        gap(word, moved)
    );
    let moves = line_moves(line, word, (off[0], line), chosen.canvas);
    assert_eq!(moves.last(), Some(&moved));
    assert!(
        moves[..moves.len() - 1]
            .iter()
            .all(|&step| gap(word, step) < WORD_LIGHTNESS_GAP)
    );
    assert!(from_canvas(chosen, moved) >= WORD_LIGHTNESS_GAP);
    assert!(hue_difference(moved, line) < 0.05);
    assert!(contrast(chosen.text, moved) > contrast(chosen.text, line));

    // Where a line tint binds secondary text and line numbers, they are
    // fitted on the moved line: with a selected row #1a2030 darker than
    // Tokyo Night's line tints, each is the least step toward `text` that
    // reads on the surfaces as adjusted, nearer its own token than the
    // step the lines drawn off need.
    let chosen = Palette {
        selected: 0x1a2030,
        ..ThemeChoice::TokyoNight.palette()
    };
    let adjusted = chosen.with_more_contrast();
    let lines = |palette: Palette| (palette.added_background, palette.removed_background);
    assert_ne!(lines(adjusted), lines(chosen), "the line tints move");
    let on_lines_drawn_off = chosen.with_raised_floors();
    let surfaces = more_contrast_text_surfaces(adjusted);
    let reads = |color: u32| {
        surfaces.iter().all(|&(_, surface, momentary)| {
            contrast(color, surface) >= more_contrast_text_floor(adjusted, surface, momentary)
        })
    };
    for (token, own, fitted, drawn_off) in [
        (
            "muted",
            chosen.muted,
            adjusted.muted,
            on_lines_drawn_off.muted,
        ),
        (
            "line_number",
            chosen.line_number,
            adjusted.line_number,
            on_lines_drawn_off.line_number,
        ),
    ] {
        assert_ne!(fitted, drawn_off, "{token} fitted on the lines drawn off");
        let step = (0..=256)
            .find(|&step| mix(own, chosen.text, step) == fitted)
            .expect("a step toward text");
        assert!(
            reads(fitted) && (step == 0 || !reads(mix(own, chosen.text, step - 1))),
            "{token} #{fitted:06x} is the least step that reads"
        );
    }

    let chosen = ThemeChoice::SolarizedLight.palette();
    let (adjusted, words, off) = diff_tints(chosen);
    let (line, moved, word) = (chosen.added_background, adjusted.added_background, words[0]);
    assert_ne!(moved, line, "Solarized Light's added line moves");
    assert!(gap(word, moved) < WORD_LIGHTNESS_GAP && gap(word, moved) > gap(word, line));
    let moves = line_moves(line, word, (off[0], line), chosen.canvas);
    assert_eq!(moves.last(), Some(&moved));
    let reach = from_canvas(chosen, moved);
    assert!(
        (WORD_LIGHTNESS_GAP..WORD_LIGHTNESS_GAP + 0.004).contains(&reach),
        "#{moved:06x} {reach:.4} from the canvas"
    );
}

/// Under More contrast a moved line stops at each of its bounds, in
/// built-in palettes and one built from Tokyo Night. Nord's added line
/// stands 0.025 from its canvas, within 0.04, so though its word stands
/// 0.032 from it between the line and the text, the line keeps its tint.
/// One Dark's added word, drawn off on the canvas side of its line,
/// steps across it, and its line keeps its tint: moved away from the
/// word, the line would step toward the text, and its first step reads
/// `text` worse than the line drawn off. Tokyo Night with a selected row #002c28 near its
/// added line's path stops the line where the next step would stand
/// nearer the selection than 0.04, short of the gap it reaches with its
/// own selection.
#[test]
fn a_moved_line_stops_at_its_bounds() {
    let gap = |word: u32, line: u32| lightness_gap(word, line).abs();
    let chosen = ThemeChoice::Nord.palette();
    let (adjusted, words, off) = diff_tints(chosen);
    let line = chosen.added_background;
    assert!(from_canvas(chosen, line) < WORD_LIGHTNESS_GAP);
    assert!(gap(words[0], line) < WORD_LIGHTNESS_GAP);
    assert!(line_moves(line, words[0], (off[0], line), chosen.canvas).is_empty());
    assert_eq!(adjusted.added_background, line, "Nord's added line");

    let chosen = ThemeChoice::OneDark.palette();
    let (adjusted, words, off) = diff_tints(chosen);
    let line = chosen.added_background;
    assert!(lightness_beyond(off[0], line, chosen) < 0. && gap(off[0], line) < WORD_LIGHTNESS_GAP);
    let moves = line_moves(line, off[0], (off[0], line), chosen.canvas);
    assert!(contrast(chosen.text, moves[0]) < contrast(chosen.text, line));
    assert_eq!(adjusted.added_background, line, "One Dark's added line");
    assert!(
        stands_beyond(words[0], line, chosen),
        "One Dark's added word steps across"
    );

    let tokyo = ThemeChoice::TokyoNight.palette();
    let chosen = Palette {
        selected: 0x002c28,
        ..tokyo
    };
    let highlights = EditorHighlights::fit(chosen, chosen.syntax_roles(None), None);
    assert_eq!(highlights.selection, 0x002c28);
    let (adjusted, words, off) = diff_tints(chosen);
    let (line, moved) = (chosen.added_background, adjusted.added_background);
    let apart = |color: u32| oklab_distance(oklab(highlights.selection), oklab(color));
    assert!(apart(line) >= HIGHLIGHT_DISTANCE && apart(moved) >= HIGHLIGHT_DISTANCE);
    assert!(gap(words[0], moved) < WORD_LIGHTNESS_GAP);
    assert_ne!(moved, line, "the line moves up to the selection's bound");
    assert_eq!(tokyo.with_more_contrast().added_background, 0x1f2f25);
    let moves = line_moves(line, words[0], (off[0], line), chosen.canvas);
    let next = moves[moves.iter().position(|&step| step == moved).unwrap() + 1];
    assert!(
        apart(next) < HIGHLIGHT_DISTANCE,
        "#{next:06x} {:.4}",
        apart(next)
    );
}

/// A line's move stops at the step before the first that fails a bound,
/// never passing it for a later step that holds every bound, in a palette
/// built from Midnight (the faint custom palette). Its removed word reads
/// lighter than its line in normal vision and darker in a protanopia
/// model, so the first steps of the line's move narrow that gap, then
/// cross it, and the steps past the crossing widen it again and hold
/// every bound, the last at the word's 0.04. The line keeps the tint drawn
/// off; kept to the steps that hold, it moved to #32202b.
#[test]
fn a_moved_line_never_passes_a_step_that_fails_a_bound() {
    let chosen = faint_custom_palette();
    let (adjusted, _, off) = diff_tints(chosen);
    let words = words_lines_move_for(chosen);
    let highlights = EditorHighlights::fit(chosen, chosen.syntax_roles(None), None);
    let (line, word) = (chosen.removed_background, words[1]);
    let holds = |step: u32| {
        let candidate = Palette {
            added_background: adjusted.added_background,
            removed_background: step,
            ..chosen
        }
        .with_raised_floors();
        highlights.stay_apart_from(step, line)
            && keeps_colour_blind_gaps(word, step, line)
            && chosen.diff_reads_as_off(chosen.syntax_roles(None), candidate, off, words)
    };
    let moves = line_moves(line, word, (off[1], line), chosen.canvas);
    assert!(
        !keeps_colour_blind_gaps(word, moves[0], line),
        "the first step narrows the word's gap in protanopia"
    );
    let past = moves.iter().copied().rev().find(|&step| holds(step));
    assert!(
        past.is_some_and(|step| lightness_gap(word, step).abs() >= WORD_LIGHTNESS_GAP),
        "a later step holds every bound at the gap: {past:x?}"
    );
    assert_eq!(
        adjusted.removed_background, line,
        "the removed line keeps its tint"
    );
}

/// A raised highlight keeps at least the luminance contrast with its line
/// that the one drawn with More contrast off has, on the same side, or
/// that one stays: the bound the selection and Find's matches are raised
/// under ([`EditorHighlights::raised`]). The fixtures are word-tint
/// inputs, where the bound was found, run through that raise directly;
/// no product path raises a word tint now, since word tints are lifted
/// ([`EditorHighlights::lifted_word_tint`]). Midnight's removed word and
/// Porcelain's added word, held only to their distance from their line
/// and their side of it in OKLab lightness, were raised through
/// saturation alone to their line's luminance (#5d0016 and #aefed9, 1.00
/// to 1.01:1, where the tints drawn off stand 1.37:1 and 1.22:1 from
/// their lines), and in a
/// protanopia and deuteranopia model the removed word turned darker than
/// its line and the added word fell from 0.067 to 0.018 from it; held to
/// the luminance too, none is raised. A highlight on the far side of its
/// line from the text on it, darker than a dark line under light text
/// here, is still raised: away from the line, so its text reaches 7:1
/// and the highlight stands further from the line in luminance than off.
#[test]
fn a_raised_highlight_keeps_its_off_luminance_contrast_with_its_line() {
    for (case, theme, removed) in [
        ("Midnight removed-word inputs", ThemeChoice::Midnight, true),
        ("Porcelain added-word inputs", ThemeChoice::Porcelain, false),
    ] {
        let chosen = theme.palette();
        let palette = chosen.with_more_contrast();
        let roles = palette.syntax_roles(Some(chosen));
        let (diff, line) = if removed {
            (palette.removed, palette.removed_background)
        } else {
            (palette.added, palette.added_background)
        };
        let own_roles = chosen.syntax_roles(None);
        let off = EditorHighlights::word_tint(chosen, own_roles, diff, line);
        let (lines, on_line) = (EditorHighlights::lines(palette), [line]);
        let drawn: Vec<_> = EditorHighlights::word_colors(roles, &lines, diff, &on_line).collect();
        let own: Vec<_> = own_roles.word_colors().into_iter().chain([diff]).collect();
        let seed = EditorHighlights::word_seed(diff, line);
        let away = EditorHighlights::away(palette);
        let fit = || EditorHighlights::raised(&drawn, &own, off, &on_line);
        assert_eq!(fit().raise(seed, away, diff), None, "{case}: none raised");
        let mut by_distance = fit();
        for apart in &mut by_distance.lines {
            apart.beyond = None;
        }
        let saturated = by_distance
            .raise(seed, away, diff)
            .expect("held only to distance and side, a tint is raised");
        assert!(
            contrast(saturated, line) < contrast(off, line),
            "{case}: held only to distance and side, #{saturated:06x} {:.3}:1 on its line, \
             off #{off:06x} {:.3}:1",
            contrast(saturated, line),
            contrast(off, line)
        );
    }

    // Darker than its dark line under light text, a highlight is raised
    // away from the line until the text reads 7:1 (6.29:1 on the one
    // drawn off).
    let (line, off, text) = (0x30343a, 0x202328, 0xa0a4aa);
    assert!(contrast(text, off) < MORE_CONTRAST_TEXT);
    let raised = HighlightFit::targeted(&[(text, MORE_CONTRAST_TEXT)], &[line])
        .at_least_as_apart_as(off)
        .raise(off, 0x000000, off)
        .expect("raised away from its line");
    assert!(
        contrast(text, raised) >= MORE_CONTRAST_TEXT
            && custom::luminance(raised) < custom::luminance(off)
            && fainter_on_its_line(raised, off, line).is_none(),
        "#{raised:06x}: text {:.3}:1, {:.3}:1 on its line, off {:.3}:1",
        contrast(text, raised),
        contrast(raised, line),
        contrast(off, line)
    );
}

/// [`EditorHighlights::current_beside`] in literal greys, each way it
/// can place the current match beside the selection, always at least
/// [`HIGHLIGHT_DISTANCE`] and [`HIGHLIGHT_LIGHTNESS_GAP`] in lightness
/// from it: raised to stand from the raised selection as far as the off
/// current match stands from the off selection, or at least that floor
/// where the two drawn off stand nearer; where none is raised, the off
/// current match beside the raised selection, or beside the off one,
/// where it stands so; or else fitted by the text rule beside the raised
/// selection, or beside the off one. Raised only as far as off where
/// that was less, the current match stood 0.003 from the selection in
/// Sandstone; kept beside a selection it stood 0.044 from by chroma
/// alone, 0.0001 in lightness in One Dark. Held to its distance from the
/// raised selection alone, the current match settled beside the other
/// matches (Omarchy alacritty-dark 0.040 to 0.024), and the raised
/// selection beside the off current match (Omarchy ristretto 0.090 to
/// 0.039).
#[test]
fn the_current_match_stands_from_a_raised_selection_as_far_as_off() {
    let apart = |a: u32, b: u32| oklab_distance(oklab(a), oklab(b));
    let (off_selection, near, far) = (0x404040, 0x434343, 0x707070);
    assert!(apart(off_selection, near) < HIGHLIGHT_DISTANCE);
    assert!(apart(off_selection, far) >= HIGHLIGHT_DISTANCE);
    // The selection's lightness at 0.05 of chroma: apart by chroma alone.
    let [lightness, ..] = oklab(off_selection);
    let tinted = from_linear(linear_in_gamut([lightness, 0.05, 0.]));
    assert!(apart(off_selection, tinted) >= HIGHLIGHT_DISTANCE);
    assert!((oklab(tinted)[0] - lightness).abs() < HIGHLIGHT_LIGHTNESS_GAP);
    let asked = std::cell::RefCell::new(Vec::new());
    let raised = |current: u32, from: f64| {
        let asked = &asked;
        move |distance: f64| {
            asked.borrow_mut().push(distance);
            (distance <= from).then_some(current)
        }
    };
    let none = || raised(0x000000, f64::NEG_INFINITY);
    let fits = std::cell::RefCell::new(Vec::new());
    // A fitted candidate beside `beside` (or any selection) that stands
    // at most `reach` from it.
    let fitted = |current: Option<u32>, beside: Option<u32>, reach: f64| {
        let fits = &fits;
        move |selection: u32, distance: f64| {
            fits.borrow_mut().push((selection, distance));
            current.filter(|_| beside.is_none_or(|beside| beside == selection) && distance <= reach)
        }
    };
    let never = || fitted(None, None, 0.);

    // Raised as far from the raised selection as off.
    let off_apart = apart(off_selection, far);
    assert_eq!(
        EditorHighlights::current_beside(
            (off_selection, far),
            0x383838,
            raised(0xaa2222, 1.),
            never()
        ),
        (0x383838, 0xaa2222),
        "raised"
    );
    assert_eq!(asked.take(), [off_apart], "asked as far as off");
    assert!(fits.take().is_empty(), "none fitted");

    // Drawn off nearer than the floor: raised to the floor, never only
    // as far as off.
    assert_eq!(
        EditorHighlights::current_beside(
            (off_selection, near),
            0x383838,
            raised(0x505050, 1.),
            never()
        ),
        (0x383838, 0x505050),
        "raised to the floor"
    );
    assert_eq!(asked.take(), [HIGHLIGHT_DISTANCE], "asked at the floor");

    // None raised: the off current match beside the raised selection
    // that stands from it as far as off, with the lightness gap.
    assert!(apart(far, 0x202020) >= off_apart);
    assert_eq!(
        EditorHighlights::current_beside((off_selection, far), 0x202020, none(), never()),
        (0x202020, far),
        "the off current match beside the raised selection"
    );
    assert_eq!(asked.take(), [off_apart], "asked once, as far as off");
    // Nearer the raised selection than off: both drawn off.
    assert!(apart(far, 0x606060) < off_apart);
    assert_eq!(
        EditorHighlights::current_beside((off_selection, far), 0x606060, none(), never()),
        (off_selection, far),
        "both drawn off"
    );
    assert!(
        fits.take().is_empty(),
        "none fitted while the off pair stands apart"
    );
    asked.take();

    // Drawn off nearer than the floor, or apart by chroma alone: fitted
    // beside the raised selection, else beside the off one, as far as
    // the pair drawn off stand apart, at least the floor.
    for off_current in [near, tinted] {
        let as_off = apart(off_selection, off_current).max(HIGHLIGHT_DISTANCE);
        assert_eq!(
            EditorHighlights::current_beside(
                (off_selection, off_current),
                0x3c3c3c,
                none(),
                fitted(Some(0x606060), None, 1.)
            ),
            (0x3c3c3c, 0x606060),
            "fitted beside the raised selection, #{off_current:06x} drawn off"
        );
        assert_eq!(
            fits.take(),
            [(0x3c3c3c, as_off)],
            "fitted beside the raised selection, as far as off"
        );
        assert_eq!(
            EditorHighlights::current_beside(
                (off_selection, off_current),
                0x3c3c3c,
                none(),
                fitted(Some(0x606060), Some(off_selection), 1.)
            ),
            (off_selection, 0x606060),
            "fitted beside the off selection, #{off_current:06x} drawn off"
        );
        assert_eq!(
            fits.take(),
            [(0x3c3c3c, as_off), (off_selection, as_off)],
            "then beside the off one"
        );
    }
    // Where no fitted candidate stands as far as off, beside either
    // selection, the floor: beside the raised selection first.
    let as_off = apart(off_selection, tinted);
    assert!(as_off > HIGHLIGHT_DISTANCE);
    assert_eq!(
        EditorHighlights::current_beside(
            (off_selection, tinted),
            0x3c3c3c,
            none(),
            fitted(Some(0x606060), None, HIGHLIGHT_DISTANCE)
        ),
        (0x3c3c3c, 0x606060),
        "fitted at the floor"
    );
    assert_eq!(
        fits.take(),
        [
            (0x3c3c3c, as_off),
            (off_selection, as_off),
            (0x3c3c3c, HIGHLIGHT_DISTANCE)
        ],
        "as far as off beside both selections, then the floor"
    );
    asked.take();
}

/// Fitted by the text rule, Find's current match keeps the distance the
/// pair drawn off stand apart wherever a fitted candidate can: here a
/// grey selection and a current match drawn off 0.10 apart through
/// chroma, under [`HIGHLIGHT_LIGHTNESS_GAP`] apart in lightness, so the
/// current match drawn off cannot stay, and none is raised. Fitted only
/// [`HIGHLIGHT_DISTANCE`] from the selection, as before, the current
/// match stood nearer it than the pair drawn off (One Dark's `#104266`,
/// 0.041 from its selection, where the pair drawn off stand 0.044 apart
/// through chroma).
#[test]
fn a_fitted_current_match_keeps_its_off_distance_where_it_can() {
    let apart = |a: u32, b: u32| oklab_distance(oklab(a), oklab(b));
    let (canvas, text, accent) = (0x202020, 0xe0e0e0, 0xc8553d);
    let off_selection = 0x404040;
    let [lightness, ..] = oklab(off_selection);
    let off_current = from_linear(linear_in_gamut([lightness, 0.102, 0.]));
    let off_apart = apart(off_selection, off_current);
    assert!(off_apart >= 0.1, "{off_apart:.4}");
    assert!((oklab(off_current)[0] - lightness).abs() < HIGHLIGHT_LIGHTNESS_GAP);
    // As [`EditorHighlights::fit_raised`] fits one: the text rule, toward
    // black and then toward white.
    let seed = mix(off_selection, accent, 64);
    let fitted = |selection: u32, distance: f64| {
        let fit =
            HighlightFit::new(&[(text, &[canvas][..])], &[canvas]).apart_from(selection, distance);
        fit.search(seed, 0x000000, accent)
            .or_else(|| fit.search(seed, 0xffffff, accent))
    };
    let floor = fitted(off_selection, HIGHLIGHT_DISTANCE).expect("one at the floor");
    assert!(
        apart(floor, off_selection) < off_apart,
        "at the floor #{floor:06x} {:.4} from the selection",
        apart(floor, off_selection)
    );
    let (selection, current) = EditorHighlights::current_beside(
        (off_selection, off_current),
        off_selection,
        |_| None,
        fitted,
    );
    assert_eq!(selection, off_selection);
    assert!(
        apart(current, selection) >= off_apart
            && (oklab(current)[0] - oklab(selection)[0]).abs() >= HIGHLIGHT_LIGHTNESS_GAP,
        "#{current:06x} {:.4} from the selection, off {off_apart:.4}",
        apart(current, selection)
    );
    assert!(contrast(text, current) >= LABEL_RULE);
}

/// Find's current match keeps the distance it stands from the other
/// matches with More contrast off, in two synthetic cases built from
/// built-in palettes, so a run without the Omarchy palettes covers it:
/// Midnight and Graphite with a grey selected row and a warm accent, in
/// which the current match drawn off stands at least
/// [`HIGHLIGHT_DISTANCE`] from the other matches. The selection keeps the
/// one drawn off, and the current match stands as far as off from the
/// selection and from the other matches, which take a colour of their
/// own, and [`HIGHLIGHT_LIGHTNESS_GAP`] from the selection in lightness
/// (the pair drawn off stand 0.05 apart, under 0.02 in lightness, so the
/// current match moves). Held only to its distance from its lines, the selection alone
/// was once raised toward the current match drawn off here (Midnight's
/// #44251e to #551205, 0.012 from the current match #591509, where the
/// selection drawn off stands 0.053 from it); held also to its luminance
/// contrast with each line, it is not. Each way the current match is
/// placed beside a raised selection is read in
/// `the_current_match_stands_from_a_raised_selection_as_far_as_off`.
#[test]
fn the_current_match_keeps_its_off_distance_from_the_other_matches() {
    for (case, base, selected, accent) in [
        ("Midnight", ThemeChoice::Midnight, 0x383838, 0xc8553d),
        ("Graphite", ThemeChoice::Graphite, 0x343335, 0xb5651d),
    ] {
        let mut custom = CustomTheme::from_base(1, case, base);
        custom.palette.set(TokenKind::Selected, selected);
        custom.palette.set(TokenKind::Accent, accent);
        let chosen = custom.palette;
        let (palette, raised) = chosen.more_contrast_fit();
        let roles = palette.syntax_roles(Some(chosen));
        let off = EditorHighlights::fit(chosen, chosen.syntax_roles(None), None);
        let on = EditorHighlights::fit(palette, roles, Some(raised));
        let apart = |current: u32, others: u32| oklab_distance(oklab(current), oklab(others));
        let off_apart = apart(off.find_current, off.selection);
        assert!(
            off_apart >= HIGHLIGHT_DISTANCE,
            "{case}: the current match drawn off stands {off_apart:.3} from the others"
        );

        assert_eq!(
            on.selection, off.selection,
            "{case}: the selection drawn off"
        );
        for (others, color) in [
            ("selection", on.selection),
            ("other matches", on.find_match),
        ] {
            assert!(
                apart(on.find_current, color) >= off_apart,
                "{case}: the current match #{:06x} {:.3} from the {others} #{color:06x}, off \
                 {off_apart:.3}",
                on.find_current,
                apart(on.find_current, color),
            );
        }
        let lightness = (oklab(on.find_current)[0] - oklab(on.selection)[0]).abs();
        assert!(
            lightness >= HIGHLIGHT_LIGHTNESS_GAP,
            "{case}: the current match #{:06x} {lightness:.4} from the selection in lightness",
            on.find_current
        );
    }
}

/// With More contrast on, no color reads worse on the text selection than
/// it does with More contrast off, nor on Find's current match where it
/// keeps or raises the one drawn off, in every palette (Find's other
/// matches are fitted by the text rule, never raised):
/// `text`, every syntax role and the patch's `added`,
/// `removed` and `hunk`, the colors those highlights are fitted under, each
/// read on the highlight drawn on at least the contrast it reads on the
/// one drawn off, and where the highlight moved, 7:1 or its own contrast
/// on the lines it is drawn on where that is lower; each highlight stands
/// from every editor line, in OKLab, at least as far as the one drawn off
/// and on the same side of it in lightness, so in a dark palette none
/// turns darker than its darkest line where the one drawn off is lighter;
/// and wherever the current match drawn off stands
/// [`HIGHLIGHT_DISTANCE`] from the other matches, the current match
/// stands from them at least as far. Where the current match or the
/// other matches can do neither and stand apart as the rules of
/// 2026-11-05 afternoon ask (the current match [`HIGHLIGHT_DISTANCE`]
/// and [`HIGHLIGHT_LIGHTNESS_GAP`] from the selection, the other matches
/// in a colour of their own), each is fitted by the text rule instead:
/// every color on it reads 4.5:1 and it stands [`HIGHLIGHT_DISTANCE`]
/// from every editor line. Fitted only to the text rule against
/// the raised syntax, they settled lighter and nearer their seeds, and
/// 213 colors read worse on them across the palettes (Midnight's strings
/// on the current match 6.18:1 where they read 6.63:1); held to the
/// distance alone, the selection turned near black in seven dark
/// palettes (Midnight's #0b3e3e to #000001), and with the current
/// match's distance taken from the raised selection, the current match
/// settled beside the other matches (Omarchy alacritty-dark 0.040 to
/// 0.024, ristretto 0.090 to 0.039).
#[gpui::test]
fn more_contrast_never_reads_worse_on_the_selection_or_find(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    const DRAWN: [&str; 12] = [
        "keyword",
        "string",
        "constant",
        "type",
        "function",
        "markup",
        "comment",
        "removed",
        "text",
        "added",
        "removed lines",
        "hunk",
    ];
    let mut failures = Vec::new();
    let (mut raised, mut kept, mut separated) = (0, 0, 0);
    let (mut current_as_off, mut current_fitted, mut matches_fitted) = (0, 0, 0);
    for (name, chosen) in more_contrast_palettes() {
        let [off, on] = [false, true].map(|more| {
            cx.update(|cx| {
                set_more_contrast(more, cx);
                chosen.apply(chosen.is_light(), None, cx);
                let applied = palette(cx);
                let lines = EditorHighlights::lines(applied);
                let drawn: Vec<(u32, Vec<u32>)> = EditorHighlights::patch_colors(
                    applied,
                    applied.syntax_roles(more.then_some(chosen)),
                    &lines,
                )
                .into_iter()
                .map(|(color, on)| (color, on.to_vec()))
                .collect();
                (editor_highlights(cx), drawn, lines)
            })
        });
        let ((off_tints, was, _), (on_tints, is, lines)) = (off, on);
        if on_tints.selection == off_tints.selection {
            kept += 1;
        } else {
            raised += 1;
        }
        let darkest = lines
            .iter()
            .map(|&line| oklab(line)[0])
            .fold(f64::INFINITY, f64::min);
        for (highlight, off_tint, on_tint) in [
            ("selection", off_tints.selection, on_tints.selection),
            ("Find match", off_tints.find_match, on_tints.find_match),
            (
                "current Find match",
                off_tints.find_current,
                on_tints.find_current,
            ),
        ] {
            // How the highlight reads worse or stands nearer than off, if
            // it does.
            let mut worse = Vec::new();
            for ((color, (was, _)), (is, on)) in DRAWN.iter().zip(&was).zip(&is) {
                let (was, is) = (*was, *is);
                let (off_ratio, on_ratio) = (contrast(was, off_tint), contrast(is, on_tint));
                if on_ratio < off_ratio {
                    worse.push(format!(
                        "{name} {color} #{is:06x} on the {highlight} #{on_tint:06x} \
                         {on_ratio:.3}:1, off #{was:06x} on #{off_tint:06x} {off_ratio:.3}:1"
                    ));
                }
                let floor = on
                    .iter()
                    .map(|&beneath| contrast(is, beneath))
                    .fold(MORE_CONTRAST_TEXT, f64::min)
                    .max(LABEL_RULE);
                if on_tint != off_tint && on_ratio < floor {
                    worse.push(format!(
                        "{name} {color} on the moved {highlight} #{on_tint:06x} \
                         {on_ratio:.3}:1, needs {floor:.3}"
                    ));
                }
            }
            for line in lines {
                let apart = |tint: u32| oklab_distance(oklab(tint), oklab(line));
                if apart(on_tint) < apart(off_tint) {
                    worse.push(format!(
                        "{name} {highlight} #{on_tint:06x} {:.3} from the line #{line:06x}, \
                         off #{off_tint:06x} {:.3}",
                        apart(on_tint),
                        apart(off_tint)
                    ));
                }
                let side = |tint: u32| oklab(tint)[0].total_cmp(&oklab(line)[0]);
                if side(on_tint) != side(off_tint) {
                    worse.push(format!(
                        "{name} {highlight} #{on_tint:06x} {:?} the line #{line:06x} in \
                         lightness, off #{off_tint:06x} {:?}",
                        side(on_tint),
                        side(off_tint)
                    ));
                }
                if let Some(failure) = fainter_on_its_line(on_tint, off_tint, line) {
                    worse.push(format!("{name} {highlight} {failure}"));
                }
            }
            if !chosen.is_light() && oklab(off_tint)[0] > darkest && oklab(on_tint)[0] <= darkest {
                worse.push(format!(
                    "{name} {highlight} #{on_tint:06x} darker than the darkest line, off \
                     #{off_tint:06x} lighter"
                ));
            }
            if worse.is_empty() {
                current_as_off += usize::from(highlight == "current Find match");
                continue;
            }
            // The selection is always raised or drawn off; the current
            // match and the other matches may be fitted by the text rule.
            // Under More contrast the patch draws its text in the fitted
            // roles ([`PatchText`]), so the diff colors are not text there.
            let fitted = highlight != "selection"
                && is
                    .iter()
                    .zip(DRAWN)
                    .filter(|(_, color)| !matches!(*color, "added" | "removed lines" | "hunk"))
                    .all(|(&(color, _), _)| contrast(color, on_tint) >= LABEL_RULE)
                && lines
                    .iter()
                    .all(|&line| oklab_distance(oklab(on_tint), oklab(line)) >= HIGHLIGHT_DISTANCE);
            if fitted {
                match highlight {
                    "current Find match" => current_fitted += 1,
                    _ => matches_fitted += 1,
                }
            } else {
                failures.extend(worse);
            }
        }
        let beside = |tints: EditorHighlights| {
            oklab_distance(oklab(tints.find_current), oklab(tints.find_match))
        };
        if beside(off_tints) >= HIGHLIGHT_DISTANCE {
            separated += 1;
            if beside(on_tints) < beside(off_tints) {
                failures.push(format!(
                    "{name} current Find match #{:06x} {:.3} from the other matches \
                     #{:06x}, off #{:06x} {:.3} from #{:06x}",
                    on_tints.find_current,
                    beside(on_tints),
                    on_tints.find_match,
                    off_tints.find_current,
                    beside(off_tints),
                    off_tints.find_match
                ));
            }
        }
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Held to their off luminance contrast with every line, the
    // selection and current match are rarely raised; each way the
    // current match is placed beside a raised selection is read in
    // `the_current_match_stands_from_a_raised_selection_as_far_as_off`.
    assert!(
        kept > 0 && separated > 0 && current_as_off > 0 && current_fitted > 0 && matches_fitted > 0,
        "selections raised {raised}, kept {kept}; current matches apart off {separated}, \
         kept or raised {current_as_off}, fitted {current_fitted}; other matches fitted \
         {matches_fitted}"
    );
}

/// Under More contrast the editor highlights keep the rules decided on
/// 2026-11-05, in every palette and in [`faint_custom_palette`], a
/// palette made from a built-in; a word steps across its line on each
/// side outside the Omarchy palettes, so a run without them (macOS)
/// reads the step on both sides. Each changed-word tint stands beyond
/// its line tint from the canvas: further from it in OKLab lightness, on
/// the same side, and at least [`HIGHLIGHT_DISTANCE`] from the line, with
/// every color drawn on it as text (`text`, every syntax role but
/// `removed` and the patch text the Diff view draws on it) reading the
/// text rule; a word that stepped across, one that does not stand beyond
/// its line as lifted ([`stands_beyond`]: drawn off on its canvas side, or
/// left nearer it than [`HIGHLIGHT_DISTANCE`] by its line's move), stands
/// [`HIGHLIGHT_LIGHTNESS_GAP`] beyond its line in lightness, or short of it only where no step that
/// far reads the text rule ([`the_gap_cannot_read`]: One Dark's added
/// word, whose raised keyword would read 4.39:1).
/// Find's other matches stand [`HIGHLIGHT_DISTANCE`] and
/// [`HIGHLIGHT_LIGHTNESS_GAP`] in lightness from the selection, the
/// current match and both word tints, [`HIGHLIGHT_DISTANCE`] from every
/// editor line, and every color drawn on them as text (`text` and every
/// role, the patch text among them) reads the text rule; and
/// the selection and the current match stand as far apart, with the
/// gap. With More contrast off, 31 word tints across the palettes lay on
/// their line's canvas side (Braden's removed word `#fdf7f8` on its line
/// `#f9e5eb`), Find's other matches drew the selection's colour in every
/// palette, and the selection and current match stood 0.003 apart in
/// Sandstone and 0.044 apart in One Dark by chroma alone; held to its
/// distance from its line alone, Solarized Dark's added word stepped
/// across to 0.0004 beyond it.
#[gpui::test]
fn more_contrast_keeps_the_highlight_rules_in_every_palette(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let distance = |a: u32, b: u32| oklab_distance(oklab(a), oklab(b));
    let lightness = |a: u32, b: u32| (oklab(a)[0] - oklab(b)[0]).abs();
    let mut failures = Vec::new();
    let mut crossed_in = [Vec::new(), Vec::new()];
    for (name, chosen) in more_contrast_palettes() {
        let (applied, on) = cx.update(|cx| {
            set_more_contrast(true, cx);
            chosen.apply(chosen.is_light(), None, cx);
            (palette(cx), editor_highlights(cx))
        });
        let roles = applied.syntax_roles(Some(chosen));
        // The words as lifted, or drawn off on the canvas side, before
        // any steps across.
        let lifted = words_lines_move_for(chosen);
        for (index, side, (diff, line), word, drawn) in [
            (
                0,
                "added",
                (chosen.added, applied.added_background),
                on.added_word,
                [on.patch_text.added],
            ),
            (
                1,
                "removed",
                (chosen.removed, applied.removed_background),
                on.removed_word,
                [on.patch_text.removed],
            ),
        ] {
            // Short of standing beyond its line as the line was moved
            // for it, drawn off on its canvas side or left nearer it than
            // [`HIGHLIGHT_DISTANCE`] by its line's move, the word stepped
            // across.
            let crossed = !stands_beyond(lifted[index], line, chosen);
            let beyond = lightness_beyond(word, line, chosen);
            let colors: Vec<u32> = roles.word_colors().into_iter().chain(drawn).collect();
            let short = crossed
                && beyond < HIGHLIGHT_LIGHTNESS_GAP
                && !the_gap_cannot_read(&colors, diff, line, chosen);
            if beyond <= 0. || short {
                failures.push(format!(
                    "{name} {side} word #{word:06x} {beyond:+.4} beyond its line \
                     #{line:06x}{}",
                    if crossed { ", stepped across" } else { "" }
                ));
            }
            if distance(word, line) < HIGHLIGHT_DISTANCE {
                failures.push(format!(
                    "{name} {side} word #{word:06x} {:.4} from its line #{line:06x}",
                    distance(word, line)
                ));
            }
            for color in colors {
                if contrast(color, word) < LABEL_RULE {
                    failures.push(format!(
                        "{name} #{color:06x} on the {side} word #{word:06x} {:.3}:1",
                        contrast(color, word)
                    ));
                }
            }
            if crossed {
                crossed_in[index].push(name.clone());
            }
        }
        for (other, color) in [
            ("selection", on.selection),
            ("current match", on.find_current),
            ("added word", on.added_word),
            ("removed word", on.removed_word),
        ] {
            if distance(on.find_match, color) < HIGHLIGHT_DISTANCE
                || lightness(on.find_match, color) < HIGHLIGHT_LIGHTNESS_GAP
            {
                failures.push(format!(
                    "{name} Find match #{:06x} {:.4} from the {other} #{color:06x}, {:.4} in \
                     lightness",
                    on.find_match,
                    distance(on.find_match, color),
                    lightness(on.find_match, color)
                ));
            }
        }
        let lines = EditorHighlights::lines(applied);
        for line in lines {
            if distance(on.find_match, line) < HIGHLIGHT_DISTANCE {
                failures.push(format!(
                    "{name} Find match #{:06x} {:.4} from the line #{line:06x}",
                    on.find_match,
                    distance(on.find_match, line)
                ));
            }
        }
        for color in roles.colors() {
            if contrast(color, on.find_match) < LABEL_RULE {
                failures.push(format!(
                    "{name} #{color:06x} on the Find match #{:06x} {:.3}:1",
                    on.find_match,
                    contrast(color, on.find_match)
                ));
            }
        }
        if distance(on.selection, on.find_current) < HIGHLIGHT_DISTANCE
            || lightness(on.selection, on.find_current) < HIGHLIGHT_LIGHTNESS_GAP
        {
            failures.push(format!(
                "{name} current match #{:06x} {:.4} from the selection #{:06x}, {:.4} in \
                 lightness",
                on.find_current,
                distance(on.selection, on.find_current),
                on.selection,
                lightness(on.selection, on.find_current)
            ));
        }
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Words drawn off on their line's canvas side step across on both
    // sides, in the built-in palettes and the palette made from one.
    for (side, names) in ["added", "removed"].into_iter().zip(&crossed_in) {
        assert!(
            names.iter().any(|name| !name.starts_with("Omarchy ")),
            "no {side} word drawn off on its line's canvas side outside the Omarchy \
             palettes: {names:?}"
        );
    }
}

/// With More contrast off, the selection, Find's other and current
/// matches and the changed-word tints draw exactly the colours they drew
/// before More contrast's highlight rules (a dark and a light palette),
/// and no changed word draws a rule: Off is the palette's tuned look and
/// runs none of those rules.
#[gpui::test]
fn more_contrast_off_draws_the_highlights_as_before(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    for (choice, drawn) in [
        (
            ThemeChoice::Midnight,
            [0x0b3e3e, 0x0b3e3e, 0x004836, 0x114939, 0x5f3241],
        ),
        (
            ThemeChoice::Daylight,
            [0xbff6e7, 0xbff6e7, 0x93fde6, 0xc3f5de, 0xfcf6f7],
        ),
    ] {
        let highlights = cx.update(|cx| {
            set_more_contrast(false, cx);
            choice.apply(None, cx);
            editor_highlights(cx)
        });
        assert_eq!(
            [
                highlights.selection,
                highlights.find_match,
                highlights.find_current,
                highlights.added_word,
                highlights.removed_word,
            ],
            drawn,
            "{choice:?}: selection, Find match, current match, added and removed words"
        );
        assert_eq!(
            (highlights.added_rule, highlights.removed_rule),
            (None, None),
            "{choice:?}: no changed-word rule"
        );
    }
}

/// A hovered row never reads heavier than the selected row, in every
/// built-in and Omarchy palette and in [`faint_custom_palette`], with
/// More contrast off and on: on the canvas, the panel and `subtle`,
/// `hover` stands nearer than `selected` in OKLab lightness, in ΔEOK and
/// in WCAG luminance contrast, and both move from each surface the same
/// way, away from the canvas (darker in a light palette, lighter in a
/// dark one), in OKLab lightness and in luminance, so hover over
/// `subtle` never turns toward the canvas. One Light's hover stood 0.020
/// further from its canvas in lightness than its selected row, Kanagawa
/// Wave's 0.011 and Kanagawa Lotus's 0.0015, until One Light's
/// `selected` (`#e9edff` to `#e0e4f6`), Kanagawa Wave's `hover`
/// (`#363646` to `#323242`) and Kanagawa Lotus's `selected` (`#c7d7e0` to
/// `#c4d4dd`) were tuned; Lotus's hover lightened to `#ede6bc` instead
/// stood lighter than its `subtle` (`#e5ddb0`), so a hovered row on it
/// turned toward the canvas, 1.051:1 from the canvas where the selected
/// row stands 1.230:1.
#[gpui::test]
fn a_hovered_row_never_reads_heavier_than_the_selected_row(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    for (name, chosen) in more_contrast_palettes() {
        for more in [false, true] {
            let applied = cx.update(|cx| {
                set_more_contrast(more, cx);
                chosen.apply(chosen.is_light(), None, cx);
                palette(cx)
            });
            let (hover, selected) = (applied.hover, applied.selected);
            for (surface, background) in [
                ("canvas", applied.canvas),
                ("panel", applied.panel),
                ("subtle", applied.subtle),
            ] {
                let lightness = |color: u32| (oklab(color)[0] - oklab(background)[0]).abs();
                let apart = |color: u32| oklab_distance(oklab(color), oklab(background));
                let ratio = |color: u32| contrast(color, background);
                if lightness(hover) >= lightness(selected)
                    || apart(hover) >= apart(selected)
                    || ratio(hover) >= ratio(selected)
                {
                    failures.push(format!(
                        "{name}, More contrast {more}: hover #{hover:06x} {:.4} from the \
                         {surface} #{background:06x} in lightness, {:.4} in ΔEOK and \
                         {:.4}:1, the selected row #{selected:06x} {:.4}, {:.4} and {:.4}:1",
                        lightness(hover),
                        apart(hover),
                        ratio(hover),
                        lightness(selected),
                        apart(selected),
                        ratio(selected)
                    ));
                }
                // Away from the canvas: darker in a light palette, lighter in a dark one.
                let side = if applied.is_light() {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
                let away = |color: u32| {
                    oklab(color)[0].total_cmp(&oklab(background)[0]) == side
                        && luminance(color).total_cmp(&luminance(background)) == side
                };
                for (state, color) in [("hover", hover), ("selected row", selected)] {
                    if !away(color) {
                        failures.push(format!(
                            "{name}, More contrast {more}: the {state} #{color:06x} moves \
                             from the {surface} #{background:06x} toward the canvas \
                             #{:06x}",
                            applied.canvas
                        ));
                    }
                }
            }
        }
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
