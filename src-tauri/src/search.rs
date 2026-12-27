//! Cross-chat message search (0.15.0).
//!
//! The index itself is maintained by triggers (migration 042); this module is
//! the query side — turning what a person typed into an FTS5 query that cannot
//! throw, and joining the hits back to the chats they came from.

use serde::Serialize;
use sqlx::SqlitePool;

/// How many hits a single search returns. Cross-chat search is a way to *find
/// the conversation*, not to read results in place, so a long tail is wasted
/// work — the user opens the chat and reads it there.
const LIMIT: i64 = 50;

/// How many different words are asked. Each costs a read of all the places it is in, so a pasted page took seconds.
// shortcut: a longer paste also finds a message that lacks only some of its shorter words; ask them all if that is ever noticed.
const WORDS: usize = 40;

/// One matching message, with enough of its chat to be worth showing.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub message_id: String,
    pub chat_id: String,
    pub chat_title: String,
    /// Null for a top-level chat; set for a sub-agent or a branch, so the UI
    /// can say which conversation this actually lives under.
    pub parent_chat_id: Option<String>,
    pub role: String,
    /// The matching text with STX/ETX around each hit. Control characters
    /// rather than markup because the snippet is rendered as text — a `<b>`
    /// here would either escape visibly or invite injection from message
    /// content.
    pub snippet: String,
    pub created_at: i64,
}

/// Turns a person's words into an FTS5 MATCH expression that is always valid.
///
/// FTS5's query language is a real grammar: bare `AND`, an unbalanced quote, a
/// stray `*` or a `-` at the front are all syntax errors, and a search box that
/// throws while you are still typing is worse than one that returns nothing.
/// Every token is quoted as a phrase (doubling any internal quote), which
/// strips the operators of their meaning, and the last token gets `*` so
/// results narrow as the user types rather than appearing only on the space.
///
/// A word said twice is asked once, and of more than [`WORDS`] only the longest are asked.
///
/// A word with a Russian е or ё is looked for in both spellings: people write one for the other, and the index keeps them
/// apart. Other marked Cyrillic letters (й, ї) are letters of their own, here as in Find in a chat (`foldText.ts`).
pub fn to_match_query(input: &str) -> Option<String> {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let last = tokens.len() - 1;
    let mut seen = std::collections::HashSet::new();
    // A token of only punctuation tokenizes to nothing, and `""` is itself
    // a syntax error, so drop it rather than emit an empty phrase.
    let mut asked: Vec<(usize, &str)> = tokens.iter().copied().enumerate()
        .filter(|(_, tok)| tok.chars().any(|c| c.is_alphanumeric()) && seen.insert(tok.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()))
        .collect();
    if asked.len() > WORDS {
        asked.sort_by_key(|(_, tok)| std::cmp::Reverse(tok.chars().count()));
        asked.truncate(WORDS);
    }
    let mut out = String::new();
    for (i, tok) in asked {
        if !out.is_empty() {
            out.push_str(" AND ");
        }
        // Prefix-match the token still being typed, so results narrow with
        // each keystroke instead of only when the space is pressed.
        let star = if i == last { "*" } else { "" };
        let ways: Vec<String> = spellings(tok).iter().map(|w| format!("\"{}\"{star}", w.replace('"', "\"\""))).collect();
        out.push_str(&if ways.len() > 1 { format!("({})", ways.join(" OR ")) } else { ways.concat() });
    }
    if out.is_empty() { None } else { Some(out) }
}

/// `tok` as it is, all in е, and with one е as ё: a Russian word has one ё, seldom two.
// shortcut: with over 20 of them (a pasted run without spaces) only as it is typed.
pub(crate) fn spellings(tok: &str) -> Vec<String> {
    if !tok.contains(['е', 'ё', 'Е', 'Ё']) {
        return vec![tok.to_string()];
    }
    let word = tok.to_lowercase().replace("е\u{308}", "ё");
    let plain = word.replace('ё', "е");
    let mut ways = vec![word];
    if (1..=20).contains(&plain.matches('е').count()) {
        ways.push(plain.clone());
        ways.extend(plain.match_indices('е').map(|(i, e)| format!("{}ё{}", &plain[..i], &plain[i + e.len()..])));
    }
    ways.sort();
    ways.dedup();
    ways
}

/// A letter of a script whose words are not (or not only) set apart by spaces.
fn joined(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x06FF | 0x0750..=0x077F | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// Messages holding every word of `query` anywhere, newest first.
// shortcut: reads every message's text; a trigram index when that takes too long to type against.
async fn search_inside(db: &SqlitePool, query: &str) -> Result<Vec<SearchHit>, sqlx::Error> {
    // Marks round a word are not part of it, as in the index. A whole page pasted in is looked for by how it starts: SQLite
    // takes only so many words, and only so long a one.
    let mark = |c: char| c.is_ascii_punctuation() || matches!(c as u32, 0x05BE | 0x05F3 | 0x05F4 | 0x060C | 0x061B | 0x061F | 0x06D4 | 0x2010..=0x203A | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F | 0x30FB | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF5F..=0xFF65);
    let start = query.char_indices().nth(1000).map_or(query, |(i, _)| &query[..i]);
    let words: Vec<&str> = start.split_whitespace().map(|w| w.trim_matches(mark)).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let like = r"messages_fts.body LIKE ? ESCAPE '\'";
    // Each way of writing it is another look at every message's whole text: only Korean has more than one.
    let ways: Vec<Vec<String>> = words.iter().map(|w| { let mut v = crate::util::names::hangul(w).to_vec(); v.sort(); v.dedup(); v }).collect();
    let every = ways.iter().map(|v| format!("({})", vec![like; v.len()].join(" OR "))).collect::<Vec<_>>().join(" AND ");
    let sql = format!(
        "{} SELECT m.id AS message_id, m.chat_id, c.title AS chat_title, c.parent_chat_id, m.role, messages_fts.body AS snippet, m.created_at
           FROM messages_fts JOIN messages m ON m.rowid = messages_fts.rowid JOIN chats c ON c.id = m.chat_id
          WHERE {every} AND m.chat_id NOT IN (SELECT id FROM locked)
          ORDER BY m.created_at DESC LIMIT {LIMIT}",
        crate::chat_lock::HIDDEN_CTE
    );
    let mut q = sqlx::query_as::<_, SearchHit>(&sql);
    for w in ways.iter().flatten() {
        q = q.bind(format!("%{}%", w.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_")));
    }
    let mut hits = q.fetch_all(db).await?;
    for h in &mut hits {
        let found = ways[0].iter().find(|w| h.snippet.contains(w.as_str()));
        h.snippet = around(&h.snippet, found.map_or(words[0], |w| w));
    }
    Ok(hits)
}

/// The stretch of `body` around `word` (case aside as `LIKE` has it), marked as `snippet()` marks a hit.
fn around(body: &str, word: &str) -> String {
    let Some(at) = body.to_ascii_lowercase().find(&word.to_ascii_lowercase()) else { return body.chars().take(60).collect() };
    let start = at - crate::util::names::cut_tail(&body[..at], 24).len();
    let (word, rest) = body[at..].split_at(word.len());
    let end = crate::util::names::cut(rest, 40).len();
    let cut = |yes: bool| if yes { "…" } else { "" };
    format!("{}{}\u{2}{word}\u{3}{}{}", cut(start > 0), &body[start..at], &rest[..end], cut(end < rest.len()))
}

/// Searches every message of every chat. Ordered by relevance (bm25), which
/// for a short query is mostly "how rare are these words here" — a passing
/// mention loses to the chat that is about the thing.
pub async fn search_messages(db: &SqlitePool, query: &str) -> Result<Vec<SearchHit>, sqlx::Error> {
    let match_query = to_match_query(query);
    // The index's words end at a space, so it can't find one inside a run of Japanese, Chinese or Thai,
    // behind an Arabic or Hebrew prefix, or made of emoji alone: those are looked for letter by letter.
    if query.chars().any(|c| joined(c) || matches!(c as u32, 0x1100..=0x11FF)) || (match_query.is_none() && !query.is_ascii()) {
        return search_inside(db, query).await;
    }
    let Some(match_query) = match_query else {
        return Ok(Vec::new());
    };
    // The join to `messages` is load-bearing rather than decoration: it is what
    // makes an index entry that outlived its message — a cascade delete whose
    // trigger did not fire — invisible, instead of a hit on a chat that is gone.
    //
    // Locked chats (and their branches and sub-agents) are left out here, in
    // the query, so they never take a place under the LIMIT; a search box must
    // not be a way to read a locked chat a snippet at a time.
    sqlx::query_as::<_, SearchHit>(&format!(
        r#"
        {}
        SELECT m.id             AS message_id,
               m.chat_id        AS chat_id,
               c.title          AS chat_title,
               c.parent_chat_id AS parent_chat_id,
               m.role           AS role,
               snippet(messages_fts, 0, char(2), char(3), '…', 12) AS snippet,
               m.created_at     AS created_at
          FROM (
                -- Rank and cut first; snippet() below then runs for LIMIT rows, not every
                -- match (a common word in 5,000 long messages took 2 s to snippet).
                SELECT m.rowid AS rid
                  FROM messages_fts
                  JOIN messages m ON m.rowid = messages_fts.rowid
                  JOIN chats    c ON c.id    = m.chat_id
                 WHERE messages_fts MATCH ?1
                   AND m.chat_id NOT IN (SELECT id FROM locked)
                 ORDER BY bm25(messages_fts), m.created_at DESC
                 LIMIT ?2
               ) top
          JOIN messages_fts ON messages_fts.rowid = top.rid
          JOIN messages m ON m.rowid = top.rid
          JOIN chats    c ON c.id    = m.chat_id
         WHERE messages_fts MATCH ?1
         ORDER BY bm25(messages_fts), m.created_at DESC
        "#,
        crate::chat_lock::HIDDEN_CTE
    ))
    .bind(&match_query)
    .bind(LIMIT)
    .fetch_all(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        for (id, title) in [("c1", "Roofing quote"), ("c2", "Tax return")] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1,?2,0,0)")
                .bind(id)
                .bind(title)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    fn text(s: &str) -> String {
        json!([{ "type": "text", "text": s }]).to_string()
    }

    async fn add(pool: &SqlitePool, id: &str, chat: &str, role: &str, content: &str) {
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1,?2,?3,?4,0)",
        )
        .bind(id)
        .bind(chat)
        .bind(role)
        .bind(content)
        .execute(pool)
        .await
        .unwrap();
    }

    /// The whole premise of doing this in the schema: the trigger has to reach
    /// into the content JSON, which means SQLite has to allow
    /// `json_each(new.content)` in a trigger body. If this passes, the index
    /// maintains itself from every write path there is.
    #[tokio::test]
    async fn a_message_is_searchable_as_soon_as_it_is_written() {
        let pool = pool().await;
        add(&pool, "m1", "c1", "user", &text("How much for a colorsteel roof?")).await;

        let hits = search_messages(&pool, "colorsteel").await.unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, "m1");
        assert_eq!(hits[0].chat_title, "Roofing quote");
        assert!(
            hits[0].snippet.contains('\u{2}'),
            "the hit should be marked: {:?}",
            hits[0].snippet
        );
    }

    /// Only what the user can see in the transcript. `hidden_text` is context
    /// injected behind their back, and a tool result is not theirs at all.
    #[tokio::test]
    async fn hidden_parts_and_tool_rows_stay_out_of_the_index() {
        let pool = pool().await;
        add(
            &pool,
            "m1",
            "c1",
            "user",
            &json!([{ "type": "hidden_text", "text": "sarsaparilla" }]).to_string(),
        )
        .await;
        add(&pool, "m2", "c1", "tool", &text("sarsaparilla")).await;
        add(&pool, "m3", "c1", "assistant", &text("sarsaparilla is visible")).await;

        let hits = search_messages(&pool, "sarsaparilla").await.unwrap();
        assert_eq!(hits.len(), 1, "only the assistant's visible text");
        assert_eq!(hits[0].message_id, "m3");
    }

    /// A word in the middle of a sentence written without spaces, behind a prefix, or of emoji alone.
    #[tokio::test]
    async fn a_word_is_found_in_scripts_that_do_not_space_their_words() {
        let pool = pool().await;
        for (id, said) in [("ja", "来週の会議の議事録を確認する"), ("zh", "第三季度销售报告"), ("th", "รายงานการประชุมประจำสัปดาห์"), ("ar", "خطة للفريق"), ("emoji", "shipped 🚀 today")] {
            add(&pool, id, "c1", "user", &text(said)).await;
        }
        for (word, id) in [("議事録", "ja"), ("销售", "zh"), ("ประชุม", "th"), ("فريق", "ar"), ("🚀", "emoji"), ("会議 確認", "ja")] {
            let hits = search_messages(&pool, word).await.unwrap();
            assert_eq!(hits.iter().map(|h| h.message_id.as_str()).collect::<Vec<_>>(), [id], "{word}");
            assert!(hits[0].snippet.contains('\u{2}'), "{word}: {:?}", hits[0].snippet);
        }
        assert!(search_messages(&pool, "議事録 销售").await.unwrap().is_empty(), "every word, not any");
    }

    /// As the index reads them: marks round a word are not part of it, and case is aside in what is shown too.
    #[tokio::test]
    async fn a_joined_word_is_found_by_its_letters_alone() {
        let pool = pool().await;
        add(&pool, "he", "c1", "user", &text("הנה דוח חשבון של API לשבוע")).await;
        add(&pool, "ja", "c1", "user", &text(&format!("{}Tokyo会議の議事録", "前置き。".repeat(40)))).await;
        for (query, id) in [("\"חשבון\"", "he"), ("דוח - חשבון,", "he"), ("(議事録)", "ja"), ("「議事録」", "ja"), ("tokyo 会議", "ja")] {
            let hits = search_messages(&pool, query).await.unwrap();
            assert_eq!(hits.iter().map(|h| h.message_id.as_str()).collect::<Vec<_>>(), [id], "{query}");
            assert!(hits[0].snippet.contains('\u{2}'), "{query}: {}", hits[0].snippet);
        }
        assert!(search_messages(&pool, "—").await.unwrap().is_empty());
        for long in ["会議".repeat(20_000), "会議 ".repeat(5_000)] {
            search_messages(&pool, &long).await.unwrap();
        }
    }

    /// As Find in a chat has it (`foldText.ts`, tested in scripts/clocks.test.mjs).
    #[tokio::test]
    async fn russian_e_and_yo_are_one_letter_and_short_i_is_its_own() {
        let pool = pool().await;
        for (id, said) in [("yo", "Ещё один отчёт"), ("e", "еще не готово"), ("both", "трёхзвёздочный отель"), ("i", "мой дом"), ("ii", "мои дома")] {
            add(&pool, id, "c1", "user", &text(said)).await;
        }
        for (query, ids) in [
            ("ещё", vec!["e", "yo"]), ("Еще", vec!["e", "yo"]), ("ЕЩЁ", vec!["e", "yo"]), ("еще отчет", vec!["yo"]), ("отче", vec!["yo"]), ("е\u{308}", vec!["e", "yo"]),
            ("трёхзвёздочный", vec!["both"]), ("мой дом", vec!["i"]), ("мои", vec!["ii"]),
        ] {
            let mut hits: Vec<_> = search_messages(&pool, query).await.unwrap().into_iter().map(|h| h.message_id).collect();
            hits.sort();
            assert_eq!(hits, ids, "{query}");
        }
        search_messages(&pool, &"е".repeat(20_000)).await.unwrap();
    }

    /// Editing a message re-indexes it — the old words stop matching and the
    /// new ones start.
    #[tokio::test]
    async fn an_edit_moves_the_index_with_it() {
        let pool = pool().await;
        add(&pool, "m1", "c1", "user", &text("longrun spouting")).await;
        sqlx::query("UPDATE messages SET content = ?1 WHERE id = 'm1'")
            .bind(text("marley spouting"))
            .execute(&pool)
            .await
            .unwrap();

        assert!(search_messages(&pool, "longrun").await.unwrap().is_empty());
        assert_eq!(search_messages(&pool, "marley").await.unwrap().len(), 1);
    }

    /// Deleting a chat takes its messages with it by cascade. Whether or not
    /// the delete trigger fires on a cascade, the hit must not survive — which
    /// is what the join to `messages` guarantees.
    #[tokio::test]
    async fn a_deleted_chat_leaves_nothing_findable() {
        let pool = pool().await;
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        add(&pool, "m1", "c1", "user", &text("underlay")).await;
        assert_eq!(search_messages(&pool, "underlay").await.unwrap().len(), 1);

        sqlx::query("DELETE FROM chats WHERE id = 'c1'").execute(&pool).await.unwrap();
        assert!(search_messages(&pool, "underlay").await.unwrap().is_empty());
    }

    /// A search box is typed into one character at a time, so every prefix of
    /// every query has to be a legal FTS5 expression.
    #[tokio::test]
    async fn punctuation_and_operators_never_throw() {
        let pool = pool().await;
        add(&pool, "m1", "c1", "user", &text("the AND of it")).await;
        for q in ["AND", "\"", "-foo", "*", "a OR", "NOT NEAR(", "  ", "^", "c:\\path"] {
            search_messages(&pool, q)
                .await
                .unwrap_or_else(|e| panic!("{q:?} threw: {e}"));
        }
    }

    /// Results narrow while the word is still being typed.
    #[tokio::test]
    async fn the_last_word_matches_as_a_prefix() {
        let pool = pool().await;
        add(&pool, "m1", "c1", "user", &text("insulation batts")).await;
        assert_eq!(search_messages(&pool, "insul").await.unwrap().len(), 1);
        // ...but an earlier word is matched whole, or "in the" would hit
        // everything ever written.
        assert!(search_messages(&pool, "insul batts").await.unwrap().is_empty());
    }

    /// Every term has to appear — a second word narrows, it does not widen.
    #[tokio::test]
    async fn terms_are_required_not_optional() {
        let pool = pool().await;
        add(&pool, "m1", "c1", "user", &text("gutter cleaning")).await;
        add(&pool, "m2", "c2", "user", &text("gutter replacement")).await;
        assert_eq!(search_messages(&pool, "gutter").await.unwrap().len(), 2);
        assert_eq!(search_messages(&pool, "gutter cleaning").await.unwrap().len(), 1);
    }

    /// A whole page pasted in: each different word once, and only the longest when there are very many.
    #[test]
    fn a_long_paste_asks_a_few_words() {
        assert_eq!(to_match_query("the cat, the Cat the").unwrap(), "\"the\" AND \"cat,\"");
        assert_eq!(to_match_query("the cat th").unwrap(), "\"the\" AND \"cat\" AND \"th\"*");
        let page: String = (0..500).map(|i| format!("word{i} a{i} ")).collect();
        let asked = to_match_query(&page).unwrap();
        assert_eq!(asked.matches(" AND ").count() + 1, WORDS);
        assert!(!asked.contains("\"a"), "the short ones are left out");
    }

    #[test]
    fn the_match_query_is_built_from_quoted_phrases() {
        assert_eq!(to_match_query("foo bar").unwrap(), "\"foo\" AND \"bar\"*");
        assert_eq!(to_match_query("say \"hi\"").unwrap(), "\"say\" AND \"\"\"hi\"\"\"*");
        assert_eq!(to_match_query("  "), None);
        assert_eq!(to_match_query("-"), None);
    }
}
