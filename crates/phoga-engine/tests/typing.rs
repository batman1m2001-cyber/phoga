//! What the engine must produce for real Vietnamese words.
//!
//! Each case is the keystroke sequence a person actually types, and the word they expect.
//! These are the regression tests for tone placement, which is the part that decides
//! whether the engine feels right or feels broken.

use phoga_engine::{Config, Engine, Method, ToneStyle};

fn type_with(cfg: Config, keys: &str) -> String {
    let mut e = Engine::new(cfg);
    for c in keys.chars() {
        assert!(e.composes(c), "test typed a non-composing key {c:?}");
        e.key(c);
    }
    e.text().to_string()
}

fn telex(keys: &str) -> String {
    type_with(Config::default(), keys)
}

fn vni(keys: &str) -> String {
    type_with(
        Config {
            method: Method::Vni,
            ..Config::default()
        },
        keys,
    )
}

fn modern(keys: &str) -> String {
    type_with(
        Config {
            tone_style: ToneStyle::Modern,
            ..Config::default()
        },
        keys,
    )
}

#[test]
fn telex_tones_on_a_single_vowel() {
    for (keys, want) in [
        ("as", "á"),
        ("af", "à"),
        ("ar", "ả"),
        ("ax", "ã"),
        ("aj", "ạ"),
        ("a", "a"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn telex_vowel_modifiers() {
    for (keys, want) in [
        ("aa", "â"),
        ("ee", "ê"),
        ("oo", "ô"),
        ("aw", "ă"),
        ("ow", "ơ"),
        ("uw", "ư"),
        ("dd", "đ"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn bare_w_is_u_horn() {
    // No vowel to modify yet, so `w` is the vowel. This is what makes `tư` typeable.
    assert_eq!(telex("w"), "ư");
    assert_eq!(telex("tw"), "tư");
    assert_eq!(telex("W"), "Ư");
}

#[test]
fn everyday_words() {
    for (keys, want) in [
        ("tieengs", "tiếng"),
        ("Vieejt", "Việt"),
        ("ddaij", "đại"),
        ("hocj", "học"),
        ("nguoiwf", "người"),
        ("khoongr", "khổng"),
        ("ddoongf", "đồng"),
        ("chuwx", "chữ"),
        ("ddepj", "đẹp"),
        ("caamr", "cẩm"),
        ("thuongwf", "thường"),
        ("xinh", "xinh"),
        ("hoawcj", "hoặc"),
        ("quangr", "quảng"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn uo_takes_the_horn_on_both_vowels() {
    // `w` after `uo` must modify both, or `nước` comes out as `nuớc`.
    // ...and the `u` gets its horn only once something follows: there is no open `ươ`.
    assert_eq!(telex("uow"), "uơ");
    assert_eq!(telex("uown"), "ươn");
    assert_eq!(telex("huow"), "huơ");
    assert_eq!(telex("thuowr"), "thuở");
    assert_eq!(telex("uoww"), "uow");
    assert_eq!(telex("nuowcs"), "nước");
    assert_eq!(telex("ruowuj"), "rượu");
    assert_eq!(telex("thuowngf"), "thường");
}

#[test]
fn modified_vowel_wins_the_tone() {
    // Rule 1: a vowel carrying a modifier takes the tone, the later one if there are two.
    assert_eq!(telex("tieengs"), "tiếng"); // iê → ê
    assert_eq!(telex("buoonf"), "buồn"); // uô → ô
    assert_eq!(telex("ruowuj"), "rượu"); // ươu → ơ
    assert_eq!(telex("muwa"), "mưa");
    assert_eq!(telex("muwas"), "mứa"); // ưa → ư
}

#[test]
fn closed_syllables_take_the_tone_on_the_last_vowel() {
    assert_eq!(telex("hoangs"), "hoáng");
    assert_eq!(telex("nguyeenx"), "nguyễn");
    assert_eq!(telex("toanf"), "toàn");
    assert_eq!(telex("khuyeenr"), "khuyển");
}

#[test]
fn open_syllables_take_the_tone_on_the_penultimate_vowel() {
    assert_eq!(telex("mias"), "mía");
    assert_eq!(telex("muas"), "múa");
    assert_eq!(telex("aos"), "áo");
    assert_eq!(telex("khoais"), "khoái");
    assert_eq!(telex("xoays"), "xoáy");
    assert_eq!(telex("khuyur"), "khuỷu");
}

#[test]
fn qu_and_gi_put_their_vowel_in_the_onset() {
    // The `u` of `qu` and the `i` of `gi` are consonants. If they were counted as part of
    // the nucleus we would get `qủa` and `gía`, which is the classic broken-IME giveaway.
    assert_eq!(telex("quas"), "quá");
    assert_eq!(telex("quar"), "quả");
    assert_eq!(telex("gias"), "giá");
    assert_eq!(telex("giuwax"), "giữa");
    assert_eq!(telex("gieengs"), "giếng");
    assert_eq!(telex("quowr"), "quở");
    // ...but with nothing after it, that vowel *is* the nucleus.
    assert_eq!(telex("gif"), "gì");
    assert_eq!(telex("quaj"), "quạ");
}

#[test]
fn tone_style_decides_the_three_ambiguous_clusters() {
    for (keys, traditional, modern_) in [
        ("hoaf", "hòa", "hoà"),
        ("thuyr", "thủy", "thuỷ"),
        ("hoes", "hóe", "hoé"),
        ("quys", "quý", "quý"), // `qu` onset: only one vowel, so the styles agree
    ] {
        assert_eq!(telex(keys), traditional, "traditional {keys}");
        assert_eq!(modern(keys), modern_, "modern {keys}");
    }
}

#[test]
fn repeating_a_diacritic_key_escapes_it() {
    // Typing the key twice means you wanted the letter, not the mark.
    assert_eq!(telex("ass"), "as");
    assert_eq!(telex("aaa"), "aa");
    assert_eq!(telex("ddd"), "dd");
    assert_eq!(telex("eee"), "ee");
    assert_eq!(telex("toois"), "tối");
    assert_eq!(telex("tooi"), "tôi");
}

#[test]
fn z_clears_the_tone() {
    assert_eq!(telex("asz"), "a");
    assert_eq!(telex("tieengsz"), "tiêng");
    // z with no tone to clear is just a letter.
    assert_eq!(telex("z"), "z");
}

#[test]
fn case_is_preserved() {
    assert_eq!(telex("Tieengs"), "Tiếng");
    assert_eq!(telex("VIEEJT"), "VIỆT");
    assert_eq!(telex("DDaij"), "Đại");
    assert_eq!(telex("ddAij"), "đẠi");
}

#[test]
fn vni_matches_telex() {
    assert_eq!(vni("tie6ng1"), "tiếng");
    assert_eq!(vni("d9ai5"), "đại");
    assert_eq!(vni("Vie6t5"), "Việt");
    assert_eq!(vni("nuo7c1"), "nước");
    assert_eq!(vni("a8n"), "ăn");
    assert_eq!(vni("a1"), "á");
    assert_eq!(vni("a10"), "a");
}

#[test]
fn vni_digits_compose_but_telex_digits_do_not() {
    let telex_engine = Engine::new(Config::default());
    assert!(!telex_engine.composes('6'));
    assert!(telex_engine.composes('s'));

    let vni_engine = Engine::new(Config {
        method: Method::Vni,
        ..Config::default()
    });
    assert!(vni_engine.composes('6'));
}

#[test]
fn backspace_removes_one_visible_character_and_keeps_the_tone() {
    let mut e = Engine::new(Config::default());
    for c in "tieengs".chars() {
        e.key(c);
    }
    assert_eq!(e.text(), "tiếng");

    let t = e.backspace().expect("word in progress");
    assert_eq!(e.text(), "tiến");
    assert_eq!((t.backspaces, t.insert.as_str()), (1, ""));

    e.backspace().unwrap();
    assert_eq!(e.text(), "tiế");

    // Deleting the vowel that carries the tone drops the tone with it.
    e.backspace().unwrap();
    assert_eq!(e.text(), "ti");

    e.backspace().unwrap();
    assert_eq!(e.text(), "t");
    e.backspace().unwrap();
    assert_eq!(e.text(), "");

    // Nothing left: the daemon must let the real backspace through.
    assert!(e.backspace().is_none());
}

#[test]
fn transforms_are_the_minimum_edit() {
    let mut e = Engine::new(Config::default());
    let steps: Vec<(usize, String)> = "tieengs"
        .chars()
        .map(|c| {
            let t = e.key(c);
            (t.backspaces, t.insert)
        })
        .collect();

    assert_eq!(
        steps,
        vec![
            (0, "t".into()),   // t
            (0, "i".into()),   // ti
            (0, "e".into()),   // tie
            (1, "ê".into()),   // tiê  — rewrite the `e`
            (0, "n".into()),   // tiên
            (0, "g".into()),   // tiêng
            (3, "ếng".into()), // tiếng — tone lands on the ê, three chars back
        ]
    );
}

#[test]
fn replaying_transforms_reproduces_the_text() {
    // The daemon applies nothing but these edits, so a screen simulated from them must
    // match the engine's own view at every step. This is the property the whole
    // preedit-free design rests on.
    let words = [
        "tieengs", "nguyeenx", "ruowuj", "quas", "giuwax", "ddaij", "VIEEJT", "thuowngf", "khuyur",
        "hoaf", "aaa", "ass", "uow", "tw",
    ];
    for w in words {
        let mut e = Engine::new(Config::default());
        let mut screen = String::new();
        for c in w.chars() {
            let t = e.key(c);
            for _ in 0..t.backspaces {
                screen.pop();
            }
            screen.push_str(&t.insert);
            assert_eq!(screen, e.text(), "diverged while typing {w:?}");
        }
    }
}

#[test]
fn disabled_engine_passes_keys_through() {
    let mut e = Engine::new(Config::default());
    e.set_enabled(false);
    assert!(!e.composes('s'));
    let t = e.key('s');
    assert_eq!((t.backspaces, t.insert.as_str()), (0, "s"));
    assert_eq!(e.text(), "");
}

#[test]
fn reset_starts_a_new_word() {
    let mut e = Engine::new(Config::default());
    for c in "tieengs".chars() {
        e.key(c);
    }
    e.reset();
    assert_eq!(e.text(), "");
    // The next word must not be diffed against the old one.
    let t = e.key('a');
    assert_eq!((t.backspaces, t.insert.as_str()), (0, "a"));
}

#[test]
fn spell_check_refuses_impossible_diacritics() {
    let on = Config {
        spell_check: true,
        ..Config::default()
    };
    // `ng` cannot be an onset for a tone with no vowel, and `oaf` has no valid shape;
    // with the check on, the diacritic key stays a letter.
    assert_eq!(type_with(on, "nghz"), "nghz");
    // Well-formed words are untouched by the check.
    for keys in ["tieengs", "nguyeenx", "ruowuj", "quas", "ddaij"] {
        assert_eq!(
            type_with(on, keys),
            telex(keys),
            "spell check changed {keys}"
        );
    }
}

fn end(keys: &str) -> String {
    // What ends up on screen after typing `keys` and then a word break, with
    // auto-restore switched on.
    let mut e = Engine::new(Config {
        auto_restore: true,
        ..Config::default()
    });
    let mut screen = String::new();
    for c in keys.chars() {
        let t = e.key(c);
        for _ in 0..t.backspaces {
            screen.pop();
        }
        screen.push_str(&t.insert);
    }
    if let Some(t) = e.end_word().fix {
        for _ in 0..t.backspaces {
            screen.pop();
        }
        screen.push_str(&t.insert);
    }
    screen
}

#[test]
fn english_words_that_cannot_be_vietnamese_come_back_at_the_word_break() {
    for w in [
        "windows", "class", "your", "for", "user", "error", "street", "browser", "server",
        "address", "process", "access", "password", "first", "after", "west",
    ] {
        assert_eq!(end(w), w, "{w} should be restored to what was typed");
    }
}

#[test]
fn real_vietnamese_is_never_restored() {
    for (keys, want) in [
        ("tieengs", "tiếng"),
        ("Vieejt", "Việt"),
        ("nguoiwf", "người"),
        ("quoocs", "quốc"),
        ("gieengs", "giếng"),
        ("gieeng", "giêng"),
        ("gif", "gì"),
        ("giuwax", "giữa"),
        ("nuowcs", "nước"),
        ("ruowuj", "rượu"),
        ("khuyur", "khuỷu"),
        ("quyeenr", "quyển"),
        ("quyts", "quýt"),
        ("quynhf", "quỳnh"),
        ("thuowr", "thuở"),
        ("xooong", "xoong"),
        ("ddawsk", "đắk"),
        ("lawsk", "lắk"),
        ("yeeu", "yêu"),
        ("uwowng", "ương"),
        ("khoer", "khỏe"),
        ("hoaf", "hòa"),
        ("nghieeng", "nghiêng"),
        ("ddi", "đi"),
        ("tooi", "tôi"),
        ("ow", "ơ"),
        ("uw", "ư"),
        ("ddoocj", "độc"),
        ("muoons", "muốn"),
        ("khuaays", "khuấy"),
        ("huynhf", "huỳnh"),
        ("thichs", "thích"),
        ("eechs", "ếch"),
    ] {
        assert_eq!(end(keys), want, "{keys} is Vietnamese and must be kept");
    }
}

#[test]
fn abbreviations_without_a_vowel_are_left_alone() {
    // People type these on purpose all day long.
    for (keys, want) in [("ddc", "đc"), ("ddt", "đt"), ("ddh", "đh"), ("kdd", "kđ")] {
        assert_eq!(end(keys), want);
    }
}

#[test]
fn well_formed_lookalikes_are_kept_which_is_what_the_undo_key_is_for() {
    // Shape checking cannot tell these from Vietnamese, because they are Vietnamese.
    assert_eq!(end("test"), "tét");
    assert_eq!(end("was"), "ứa");
    assert_eq!(end("is"), "í");
    assert_eq!(end("down"), "dơn");
}

#[test]
fn the_undo_key_puts_back_exactly_what_was_typed() {
    let mut e = Engine::new(Config::default());
    for c in "test".chars() {
        e.key(c);
    }
    assert_eq!(e.text(), "tét");
    let t = e.restore().expect("the word was changed");
    assert_eq!((t.backspaces, t.insert.as_str()), (2, "est"));
    assert_eq!(e.text(), "", "restoring ends the word");

    // Nothing to undo on a word the engine did not touch.
    for c in "xin".chars() {
        e.key(c);
    }
    assert!(e.restore().is_none());
}

#[test]
fn a_kept_word_reports_both_forms_for_a_later_undo() {
    let mut e = Engine::new(Config::default());
    for c in "is".chars() {
        e.key(c);
    }
    let end = e.end_word();
    assert!(end.fix.is_none());
    assert_eq!(end.kept, Some(("í".to_string(), "is".to_string())));
}

#[test]
fn auto_restore_is_off_unless_asked_for() {
    let mut e = Engine::new(Config::default());
    for c in "windows".chars() {
        e.key(c);
    }
    assert!(e.end_word().fix.is_none());
}

#[test]
fn backspacing_makes_the_screen_the_new_baseline() {
    let mut e = Engine::new(Config::default());
    for c in "windows".chars() {
        e.key(c);
    }
    e.backspace();
    // The user edited by hand; phoga must not second-guess the result.
    assert!(e.end_word().fix.is_none());
}

#[test]
fn a_second_w_gives_the_letter_back() {
    // What Unikey does, and what people rely on to type a `w` without switching off.
    for (keys, want) in [
        ("ww", "w"),
        ("Ww", "W"),
        ("tww", "tw"),
        ("www", "ww"),
        ("aww", "aw"),
        ("muaww", "muaw"),
        ("twaw", "twaw"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn once_escaped_a_key_stays_a_letter_for_the_rest_of_the_word() {
    for (keys, want) in [
        ("asss", "ass"),
        ("afff", "aff"),
        ("classes", "clases"),
        ("aaaa", "aaa"),
        ("oooo", "ooo"),
        ("dddd", "ddd"),
        ("awww", "aww"),
        ("uowww", "uoww"),
        // An escaped vowel does not stop the tone: these are real words.
        ("xooongf", "xoòng"),
        ("mooocs", "moóc"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn backspace_lifts_an_escape() {
    let mut e = Engine::new(Config::default());
    for c in "aaa".chars() {
        e.key(c);
    }
    assert_eq!(e.text(), "aa");
    e.backspace();
    e.key('a');
    assert_eq!(e.text(), "â");
}

#[test]
fn w_marks_the_vowel_that_makes_a_real_nucleus() {
    for (keys, want) in [
        ("muaw", "mưa"),
        ("chuaw", "chưa"),
        ("huuw", "hưu"),
        ("cuuws", "cứu"),
        ("guiwr", "gửi"),
        ("hoawc", "hoăc"),
        ("quaw", "quă"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn a_single_w_is_enough_for_a_closed_uo() {
    for (keys, want) in [
        ("huwong", "hương"),
        ("truwongf", "trường"),
        ("nuwocs", "nước"),
        ("uwo", "ưo"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn a_doubling_key_may_come_late() {
    // Unikey lets the stroke and the circumflex be typed after the rest of the syllable.
    for (keys, want) in [
        ("dojdong", "động"),
        ("dangd", "đang"),
        ("duongwfd", "đường"),
        ("tiengse", "tiếng"),
        ("muonso", "muốn"),
        ("caua", "câu"),
        ("nganfa", "ngần"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}

#[test]
fn a_late_key_only_lands_where_vietnamese_allows_it() {
    for (keys, want) in [
        ("ngoeoj", "ngoẹo"),
        ("decided", "decided"),
        ("hoao", "hoao"),
        // And typing it again takes it back, like any other repeated key.
        ("dangdd", "dangd"),
        ("dataa", "data"),
    ] {
        assert_eq!(telex(keys), want, "telex {keys}");
    }
}
