//! The emoji panel's catalogue (FEATURES_PLAN 1.3): categories, Russian/English search
//! words and `:shortcode:` replacement in the composer. Plain Unicode text: messages
//! carry the characters themselves, so any client shows them.

/// One emoji: the character(s) and the words it is found by (lower case, space-separated).
pub struct Emoji {
    pub text: &'static str,
    pub words: &'static str,
}

pub struct Category {
    /// Section title in the panel.
    pub title: &'static str,
    /// The category's button in the panel's bottom bar.
    pub icon: &'static str,
    pub items: &'static [Emoji],
}

macro_rules! e {
    ($t:literal, $w:literal) => {
        Emoji {
            text: $t,
            words: $w,
        }
    };
}

pub static CATEGORIES: &[Category] = &[
    Category {
        title: "СМАЙЛИКИ",
        icon: "😀",
        items: &[
            e!("😀", "улыбка смех радость grin smile"),
            e!("😃", "улыбка радость smiley"),
            e!("😄", "улыбка смех smile"),
            e!("😁", "улыбка зубы grin"),
            e!("😆", "смех хохот laugh"),
            e!("😅", "пот неловко sweat"),
            e!("🤣", "ржу смех катаюсь rofl"),
            e!("😂", "смех слёзы ржу joy lol"),
            e!("🙂", "улыбка slight"),
            e!("😉", "подмигивание wink"),
            e!("😊", "румянец улыбка blush"),
            e!("😇", "ангел innocent"),
            e!("🥰", "любовь сердечки love"),
            e!("😍", "влюблён глаза сердца heart eyes"),
            e!("🤩", "звёзды восторг star"),
            e!("😘", "поцелуй kiss"),
            e!("😋", "вкусно yum"),
            e!("😛", "язык tongue"),
            e!("😜", "язык подмигивание crazy"),
            e!("🤪", "безумие zany"),
            e!("🤗", "обнимаю hug"),
            e!("🤔", "думаю хм thinking"),
            e!("🤨", "бровь сомнение raised"),
            e!("😐", "нейтрально neutral"),
            e!("😑", "без выражения expressionless"),
            e!("😶", "молчу no mouth"),
            e!("🙄", "закатил глаза eyes roll"),
            e!("😏", "ухмылка smirk"),
            e!("😬", "неловко grimace"),
            e!("😌", "облегчение relieved"),
            e!("😔", "грусть задумчиво pensive"),
            e!("😴", "сплю сон sleep"),
            e!("😷", "маска болею mask"),
            e!("🤒", "температура болею sick"),
            e!("🥵", "жарко hot"),
            e!("🥶", "холодно cold"),
            e!("😵", "головокружение dizzy"),
            e!("🤯", "взрыв мозга mind blown"),
            e!("🥳", "праздник вечеринка party"),
            e!("😎", "круто очки cool"),
            e!("🤓", "ботаник nerd"),
            e!("😕", "растерян confused"),
            e!("😟", "беспокойство worried"),
            e!("😮", "удивление wow"),
            e!("😲", "шок astonished"),
            e!("🥺", "пожалуйста умоляю pleading"),
            e!("😢", "плачу слеза cry"),
            e!("😭", "рыдаю sob"),
            e!("😱", "ужас крик scream"),
            e!("😤", "злюсь пар triumph"),
            e!("😡", "злость гнев angry"),
            e!("🤬", "ругаюсь мат cursing"),
            e!("😈", "чертёнок devil"),
            e!("💀", "череп умер skull"),
            e!("🤡", "клоун clown"),
            e!("👻", "призрак ghost"),
            e!("🤖", "робот robot"),
            e!("💩", "какашка poop"),
        ],
    },
    Category {
        title: "ЛЮДИ И ЖЕСТЫ",
        icon: "👋",
        items: &[
            e!("👋", "привет пока wave"),
            e!("🤚", "рука стоп raised hand"),
            e!("✋", "рука ладонь hand"),
            e!("👌", "окей ok"),
            e!("🤌", "итальянский pinched"),
            e!("✌️", "мир победа victory"),
            e!("🤞", "удачи скрестил fingers crossed"),
            e!("🤟", "люблю тебя love you"),
            e!("🤘", "рок rock"),
            e!("🤙", "позвони call me"),
            e!("👈", "налево left"),
            e!("👉", "направо right"),
            e!("👆", "вверх up"),
            e!("👇", "вниз down"),
            e!("👍", "класс лайк да like thumbs up"),
            e!("👎", "плохо дизлайк нет dislike thumbs down"),
            e!("✊", "кулак fist"),
            e!("👊", "удар кулак punch"),
            e!("👏", "аплодисменты хлоп clap"),
            e!("🙌", "ура руки raised hands"),
            e!("🤝", "рукопожатие сделка handshake"),
            e!("🙏", "спасибо пожалуйста молюсь pray thanks"),
            e!("💪", "сила мышцы strong"),
            e!("👀", "глаза смотрю eyes look"),
            e!("🧠", "мозг brain"),
            e!("🫡", "есть салют salute"),
            e!("🤷", "не знаю пожимаю shrug"),
            e!("🤦", "фейспалм facepalm"),
            e!("🙈", "не вижу обезьяна see no evil"),
            e!("🙉", "не слышу hear no evil"),
            e!("🙊", "молчу speak no evil"),
            e!("👶", "ребёнок baby"),
            e!("🧑‍💻", "программист компьютер coder"),
            e!("🧑‍🍳", "повар cook"),
            e!("🏃", "бегу run"),
            e!("💃", "танец dance"),
        ],
    },
    Category {
        title: "СЕРДЦА И СИМВОЛЫ",
        icon: "❤️",
        items: &[
            e!("❤️", "сердце любовь red heart love"),
            e!("🧡", "оранжевое сердце orange heart"),
            e!("💛", "жёлтое сердце yellow heart"),
            e!("💚", "зелёное сердце green heart"),
            e!("💙", "синее сердце blue heart"),
            e!("💜", "фиолетовое сердце purple heart"),
            e!("🖤", "чёрное сердце black heart"),
            e!("🤍", "белое сердце white heart"),
            e!("💔", "разбитое сердце broken heart"),
            e!("💯", "сто сотка hundred"),
            e!("🔥", "огонь круто fire"),
            e!("✨", "блеск искры sparkles"),
            e!("⭐", "звезда star"),
            e!("⚡", "молния zap"),
            e!("💥", "бум взрыв boom"),
            e!("💤", "сон zzz"),
            e!("✅", "готово галочка check done"),
            e!("❌", "нет крест cross"),
            e!("❗", "восклицательный важно exclamation"),
            e!("❓", "вопрос question"),
            e!("⚠️", "внимание warning"),
            e!("🚫", "запрет no"),
            e!("🆗", "окей ok button"),
            e!("🔔", "колокол уведомление bell"),
            e!("🔇", "без звука mute"),
            e!("🎵", "музыка нота music"),
            e!("➕", "плюс plus"),
            e!("➖", "минус minus"),
            e!("🔴", "красный круг red circle"),
            e!("🟢", "зелёный круг green circle"),
        ],
    },
    Category {
        title: "ЖИВОТНЫЕ И ПРИРОДА",
        icon: "🐶",
        items: &[
            e!("🐶", "собака пёс dog"),
            e!("🐱", "кот кошка cat"),
            e!("🐭", "мышь mouse"),
            e!("🐹", "хомяк hamster"),
            e!("🐰", "кролик заяц rabbit"),
            e!("🦊", "лиса fox"),
            e!("🐻", "медведь bear"),
            e!("🐼", "панда panda"),
            e!("🐨", "коала koala"),
            e!("🐯", "тигр tiger"),
            e!("🦁", "лев lion"),
            e!("🐮", "корова cow"),
            e!("🐷", "свинья pig"),
            e!("🐸", "лягушка frog"),
            e!("🐵", "обезьяна monkey"),
            e!("🐔", "курица chicken"),
            e!("🐧", "пингвин penguin"),
            e!("🐦", "птица bird"),
            e!("🦆", "утка duck"),
            e!("🦉", "сова owl"),
            e!("🐺", "волк wolf"),
            e!("🐴", "лошадь horse"),
            e!("🦄", "единорог unicorn"),
            e!("🐝", "пчела bee"),
            e!("🐛", "гусеница bug"),
            e!("🦋", "бабочка butterfly"),
            e!("🐢", "черепаха turtle"),
            e!("🐍", "змея snake"),
            e!("🐙", "осьминог octopus"),
            e!("🐟", "рыба fish"),
            e!("🐳", "кит whale"),
            e!("🌸", "цветок сакура blossom"),
            e!("🌹", "роза rose"),
            e!("🌻", "подсолнух sunflower"),
            e!("🌲", "ёлка дерево tree"),
            e!("🍀", "клевер удача clover"),
            e!("🌞", "солнце sun"),
            e!("🌙", "луна moon"),
            e!("🌈", "радуга rainbow"),
            e!("❄️", "снег снежинка snow"),
            e!("☔", "дождь зонт rain"),
        ],
    },
    Category {
        title: "ЕДА",
        icon: "🍕",
        items: &[
            e!("🍏", "яблоко apple"),
            e!("🍎", "яблоко красное apple"),
            e!("🍌", "банан banana"),
            e!("🍉", "арбуз watermelon"),
            e!("🍇", "виноград grapes"),
            e!("🍓", "клубника strawberry"),
            e!("🍒", "вишня cherry"),
            e!("🍑", "персик peach"),
            e!("🍍", "ананас pineapple"),
            e!("🥑", "авокадо avocado"),
            e!("🥕", "морковь carrot"),
            e!("🌽", "кукуруза corn"),
            e!("🍞", "хлеб bread"),
            e!("🧀", "сыр cheese"),
            e!("🥚", "яйцо egg"),
            e!("🍳", "яичница cooking"),
            e!("🥓", "бекон bacon"),
            e!("🍔", "бургер burger"),
            e!("🍟", "картошка фри fries"),
            e!("🍕", "пицца pizza"),
            e!("🌭", "хот-дог hotdog"),
            e!("🌮", "тако taco"),
            e!("🍣", "суши sushi"),
            e!("🍜", "лапша рамен ramen"),
            e!("🥟", "пельмени dumpling"),
            e!("🍰", "торт пирожное cake"),
            e!("🎂", "торт день рождения birthday"),
            e!("🍩", "пончик donut"),
            e!("🍪", "печенье cookie"),
            e!("🍫", "шоколад chocolate"),
            e!("🍿", "попкорн popcorn"),
            e!("☕", "кофе coffee"),
            e!("🍵", "чай tea"),
            e!("🍺", "пиво beer"),
            e!("🍻", "пиво тост cheers"),
            e!("🍷", "вино wine"),
            e!("🥤", "напиток drink"),
        ],
    },
    Category {
        title: "ЗАНЯТИЯ",
        icon: "⚽",
        items: &[
            e!("⚽", "футбол мяч soccer"),
            e!("🏀", "баскетбол basketball"),
            e!("🏐", "волейбол volleyball"),
            e!("🎾", "теннис tennis"),
            e!("🏓", "пинг-понг ping pong"),
            e!("🥊", "бокс boxing"),
            e!("🏆", "кубок победа trophy"),
            e!("🥇", "первое место золото gold"),
            e!("🎮", "игра геймпад game"),
            e!("🕹️", "джойстик joystick"),
            e!("🎲", "кубик dice"),
            e!("♟️", "шахматы chess"),
            e!("🎯", "цель дартс target"),
            e!("🎳", "боулинг bowling"),
            e!("🎸", "гитара guitar"),
            e!("🎹", "пианино piano"),
            e!("🎤", "микрофон караоке microphone"),
            e!("🎧", "наушники headphones"),
            e!("🎬", "кино фильм movie"),
            e!("🎨", "рисование art"),
            e!("🎉", "праздник ура тада party tada"),
            e!("🎊", "конфетти confetti"),
            e!("🎁", "подарок gift"),
            e!("🎈", "шарик balloon"),
            e!("🚗", "машина car"),
            e!("✈️", "самолёт plane"),
            e!("🚀", "ракета rocket"),
            e!("🏠", "дом home"),
            e!("🏖️", "пляж отпуск beach"),
            e!("⛺", "палатка tent"),
        ],
    },
    Category {
        title: "ПРЕДМЕТЫ",
        icon: "💡",
        items: &[
            e!("💡", "идея лампа idea"),
            e!("📱", "телефон phone"),
            e!("💻", "ноутбук laptop"),
            e!("🖥️", "компьютер монитор desktop"),
            e!("⌨️", "клавиатура keyboard"),
            e!("🖱️", "мышь mouse"),
            e!("📷", "фото камера camera"),
            e!("📹", "видео video"),
            e!("📞", "звонок трубка phone call"),
            e!("🔋", "батарея battery"),
            e!("🔌", "розетка plug"),
            e!("💾", "дискета сохранить save"),
            e!("📁", "папка folder"),
            e!("📄", "документ document"),
            e!("📌", "закреп кнопка pin"),
            e!("📎", "скрепка clip"),
            e!("✏️", "карандаш pencil"),
            e!("📝", "заметка memo"),
            e!("📅", "календарь calendar"),
            e!("⏰", "будильник alarm"),
            e!("⌛", "песочные часы hourglass"),
            e!("🔑", "ключ key"),
            e!("🔒", "замок lock"),
            e!("🔨", "молоток hammer"),
            e!("🛠️", "инструменты tools"),
            e!("⚙️", "шестерёнка настройки gear"),
            e!("💰", "деньги money"),
            e!("💸", "трата денег money wings"),
            e!("📦", "посылка коробка package"),
            e!("🧻", "бумага roll"),
        ],
    },
    Category {
        title: "ФЛАГИ",
        icon: "🚩",
        items: &[
            e!("🚩", "флажок flag"),
            e!("🏁", "финиш finish"),
            e!("🏳️", "белый флаг white flag"),
            e!("🏴", "чёрный флаг black flag"),
            e!("🏳️‍🌈", "радужный флаг rainbow flag"),
            e!("🇷🇺", "россия russia"),
            e!("🇺🇦", "украина ukraine"),
            e!("🇧🇾", "беларусь belarus"),
            e!("🇰🇿", "казахстан kazakhstan"),
            e!("🇺🇸", "сша usa"),
            e!("🇬🇧", "великобритания uk"),
            e!("🇩🇪", "германия germany"),
            e!("🇫🇷", "франция france"),
            e!("🇯🇵", "япония japan"),
        ],
    },
];

/// `:shortcode:` → emoji, replaced in the composer as soon as the closing colon is typed.
pub static SHORTCODES: &[(&str, &str)] = &[
    ("smile", "😄"),
    ("grin", "😁"),
    ("joy", "😂"),
    ("lol", "😂"),
    ("rofl", "🤣"),
    ("wink", "😉"),
    ("blush", "😊"),
    ("heart_eyes", "😍"),
    ("kiss", "😘"),
    ("thinking", "🤔"),
    ("neutral", "😐"),
    ("sleep", "😴"),
    ("cool", "😎"),
    ("cry", "😢"),
    ("sob", "😭"),
    ("angry", "😡"),
    ("scream", "😱"),
    ("party", "🥳"),
    ("skull", "💀"),
    ("wave", "👋"),
    ("ok", "👌"),
    ("+1", "👍"),
    ("thumbsup", "👍"),
    ("-1", "👎"),
    ("thumbsdown", "👎"),
    ("clap", "👏"),
    ("pray", "🙏"),
    ("muscle", "💪"),
    ("eyes", "👀"),
    ("shrug", "🤷"),
    ("facepalm", "🤦"),
    ("heart", "❤️"),
    ("fire", "🔥"),
    ("100", "💯"),
    ("tada", "🎉"),
    ("rocket", "🚀"),
    ("check", "✅"),
    ("x", "❌"),
    ("coffee", "☕"),
    ("beer", "🍺"),
    ("pizza", "🍕"),
];

/// Emoji whose search words match `query` (any word starts with it, or the character
/// itself), in catalogue order, without duplicates.
pub fn search(query: &str) -> Vec<&'static str> {
    let q = query.trim().trim_matches(':').to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<&'static str> = Vec::new();
    for e in CATEGORIES.iter().flat_map(|c| c.items) {
        let hit = e.text == q || e.words.split(' ').any(|w| w.starts_with(&q));
        if hit && !out.contains(&e.text) {
            out.push(e.text);
        }
    }
    out
}

/// Replaces a `:shortcode:` that ends exactly at the end of `text` (the user just typed
/// the closing colon). Returns the new text, or `None` when nothing was replaced.
pub fn replace_shortcode(text: &str) -> Option<String> {
    let body = text.strip_suffix(':')?;
    let start = body.rfind(':')?;
    let code = &body[start + 1..];
    if code.is_empty() || code.len() > 24 || code.contains(char::is_whitespace) {
        return None;
    }
    let (_, emoji) = SHORTCODES.iter().find(|(c, _)| *c == code)?;
    Some(format!("{}{}", &body[..start], emoji))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_by_russian_and_english_words() {
        assert!(search("смех").contains(&"😂"));
        assert!(search("fire").contains(&"🔥"));
        assert_eq!(search("огонь").first(), Some(&"🔥"));
        assert!(search(":smile").contains(&"😄"));
        assert!(search("").is_empty());
        assert!(search("zzzzqq").is_empty());
        let likes = search("лайк");
        assert_eq!(likes, ["👍"], "no duplicates");
    }

    #[test]
    fn shortcodes_are_replaced_only_when_closed() {
        assert_eq!(replace_shortcode("ура :tada:").as_deref(), Some("ура 🎉"));
        assert_eq!(replace_shortcode(":+1:").as_deref(), Some("👍"));
        assert_eq!(replace_shortcode("ура :tada"), None);
        assert_eq!(replace_shortcode("время 10:30:"), None, "not a code");
        assert_eq!(replace_shortcode("::"), None);
        assert_eq!(replace_shortcode(":no such:"), None);
    }

    #[test]
    fn catalogue_is_sane() {
        let mut seen = std::collections::HashSet::new();
        for c in CATEGORIES {
            assert!(!c.items.is_empty() && !c.title.is_empty());
            for e in c.items {
                assert!(seen.insert(e.text), "duplicate {}", e.text);
                assert!(!e.words.is_empty() && e.words == e.words.to_lowercase());
            }
        }
        for (code, e) in SHORTCODES {
            assert!(seen.contains(e), "{code} → {e} is in the catalogue");
        }
    }
}
