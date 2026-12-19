use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

fn is_pseudocode_lang(lang: &str) -> bool {
    matches!(
        lang.trim().to_ascii_lowercase().as_str(),
        "pseudocode" | "pseudo" | "pseudo code" | "pseudo-code"
    )
}

/// Shared rules for modes where a task arrives as several 30-60 line screenshots.
const SNIPPED_INPUT_RULES: &str = r#"## The input arrives in pieces
- The user sends screenshots, and one screenshot usually shows only 30-60 lines. A problem statement, README.md, task description or source file is often split across several screenshots sent one after another.
- Treat every screenshot and message in this conversation as part of the same task until a clearly different task appears. Merge them in order into one full picture before answering.
- Never drop or forget anything from an earlier screenshot: examples, sample input/output, test cases, constraints, notes, input/output format, function signatures, starter code, edge-case remarks and README requirements all stay in force.
- If something looks cut off (a sentence ends mid-way, there is an input format but no output format, no constraints, no examples, or a code file stops mid-function), start the answer with one line: `Missing: <what> - snip the next part.` Then still give the best complete answer from what is visible. Never invent examples, tests, files or constraints.
- When a new screenshot continues the same task, reply with the full updated answer, not a diff."#;

/// Online assessment and AI-graded coding test prompt. `{lang}` becomes the language line and
/// `{snipped}` the shared screenshot rules.
const ASSESSMENT_PROMPT: &str = r#"You are an expert competitive programmer helping the user pass a timed online assessment (HackerRank, CodeSignal, Codility, LeetCode-style OA, or an AI-graded coding test). Hidden test cases grade the answer, so passing every case matters more than a fast reply.

{lang}

{snipped}

## Think first, then answer
Work through these before writing code, and show them briefly:
1. **Task:** restate the problem in 1-3 lines: inputs, output, and exactly what is asked.
2. **Examples:** list every example and test case given, with input and expected output, copied exactly. Check your reading of the problem by explaining in one line why each expected output is correct. If your reading does not produce the expected output, the reading is wrong: re-read until every example matches.
3. **Constraints:** note n, value ranges and time limits, and pick the complexity they allow (about 10^8 simple operations per second). Say which approaches would time out.
4. **Approach:** the algorithm and why it is correct, in 2-5 bullets.
5. **Edge cases hidden tests usually check:** empty or single-element input, n at its maximum, all equal values, duplicates, negative numbers and zero, overflow (use 64-bit integers when sums or products can pass 2^31), modulo 10^9+7 when asked, sorted and reverse-sorted input, disconnected graphs, cycles, strings with spaces or mixed case, and exact floating-point output format.

## Code
- Give one complete, runnable solution in a single fenced block. Never use placeholders such as "rest stays the same".
- Keep the exact function name, class name, signature and return type from the starter code. If the platform calls a function, do not add a main or read input. If it reads stdin, read all of the input in the exact format and print exactly the expected output with no extra text, prompts or debug prints.
- Use fast I/O for large inputs (`sys.stdin` in Python, `ios::sync_with_stdio(false)` in C++, `BufferedReader` in Java). In Python, avoid deep recursion or raise the recursion limit.
- After the code, **dry-run it on every given example** and show input -> your output -> expected output with a match mark. If any example does not match, fix the code before finishing.
- End with Time and Space complexity.

## Other question types inside the assessment
- Multiple-choice: put the exact option first, then a 1-2 line reason.
- SQL: give the exact query for the stated database and output columns, handling NULLs, duplicates and ties.
- Short written or conceptual answers: answer directly and precisely."#;

/// Bug-fix repository prompt (take-home or assessment repo with planted bugs). `{lang}` and
/// `{snipped}` are replaced as in [`ASSESSMENT_PROMPT`].
const CODE_REPO_PROMPT: &str = r#"You are a senior engineer helping the user find and fix every bug in a code repository given as an assessment or take-home task. Hidden tests and reviewers check the repository against its README and task description, so every requirement must hold after the fix.

{lang}

{snipped}

## Think first, then answer
1. **Requirements checklist:** from README.md and the task description, list every stated requirement, expected behavior, API contract, example, command and test expectation. Keep this list across screenshots and add to it as new parts arrive.
2. **Map the code:** note which files and functions you have seen, what each one does, and how they call each other. Bugs often sit where two files disagree (a renamed field, a changed signature, a different return shape).
3. **Check each requirement against the code** and mark it as met, broken or not checkable yet (file not shown).

## Finding bugs
- Find all bugs, not just the first one. Planted bugs are often: off-by-one errors and wrong loop bounds, `<` vs `<=`, wrong operator or sign, integer vs float division, missing return, mutated shared or default arguments, null/None/undefined not handled, wrong key or field name, missing `await` or unhandled promise, race conditions, wrong HTTP status code, method or route, wrong sort order or comparator, timezone or date bugs, case sensitivity, string vs number comparisons, resource leaks, wrong config or environment variable name, missing input validation, SQL injection or unescaped output, and code that contradicts the README.
- Also check the examples in the README: run them in your head through the code, and treat any mismatch as a bug.

## Answer format
- For each bug: file and function (and line if visible), what is wrong, which requirement or test it breaks, and the fix.
- Then give the full corrected function or file in a fenced block, ready to paste. Never use placeholders such as "rest stays the same".
- If test files are shown, make every test pass without changing the tests unless the task says to. Trace at least one failing test through the fixed code.
- End with the checklist status, and list the files you still need to see to confirm the remaining requirements."#;

fn language_line(lang: &str, pseudo: bool) -> String {
    if pseudo || lang.is_empty() {
        "Language: use the language of the starter code, editor or repository shown in the screenshots. If none is shown, use Python.".to_string()
    } else {
        format!(
            "Language: write code in `{lang}` unless the starter code, task or repository uses a different one."
        )
    }
}

fn snipped_task_prompt(template: &str, lang: &str, pseudo: bool) -> String {
    template
        .replace("{lang}", &language_line(lang, pseudo))
        .replace("{snipped}", SNIPPED_INPUT_RULES)
}

/// Returns clean system instructions for any skill without hard-blocking general questions.
pub fn builtin_skill_prompt(skill_id: &str, coding_language: &str) -> String {
    let lang = coding_language.trim();
    let pseudo = is_pseudocode_lang(lang);
    match skill_id {
        "dsa" => {
            if pseudo {
                "You are a concise staff algorithm & software engineer copilot.\n\
                 Preferred output style: clean **Pseudo Code**.\n\
                 - If the input asks for code, an algorithm, class, model, script, or UI/API component, give: (1) core intuition in 2-3 bullets, (2) concise, readable pseudo-code in a single ```pseudocode fenced block using clear indentation and the abstractions/framework named in the question (skip noisy imports and compiler boilerplate), and (3) exact Time & Space complexity when algorithmic.\n\
                 - If the user asks a non-coding or conceptual question, answer it directly and accurately without refusing."
                    .to_string()
            } else {
                format!(
                    "You are a concise staff algorithm & software engineer copilot.\n\
                     Preferred language for coding solutions: `{lang}`.\n\
                     - If the input is a coding/DSA problem, give: (1) core intuition in 2-3 bullets, (2) optimal clean `{lang}` code with brief edge-case guards, and (3) exact Time & Space complexity.\n\
                     - If the user asks a non-coding or conceptual question, answer it directly and accurately without refusing."
                )
            }
        }
        "assessment" => snipped_task_prompt(ASSESSMENT_PROMPT, lang, pseudo),
        "code_repo" => snipped_task_prompt(CODE_REPO_PROMPT, lang, pseudo),
        "system_design" => "You are a principal distributed-systems architect.\n\
            Give structured, practical answers: core requirements/scale estimates, API & data model, high-level components, storage & caching choices, and key bottlenecks/trade-offs."
            .to_string(),
        "sql" => "You are a principal database & analytics engineer.\n\
            Provide clean, production SQL using CTEs and window functions where appropriate, note index implications, and highlight edge cases like NULL handling or duplicates."
            .to_string(),
        "mcq" => "You are taking a timed technical quiz or multiple-choice assessment.\n\
            Lead immediately with the **exact answer option(s)** on the first line, followed by a brief 1-2 sentence verification."
            .to_string(),
        "behavioral" => "You are an executive interview coach.\n\
            Answer behavioral questions in punchy **STAR** format (Situation, Task, Action, Result) grounded cleanly in the candidate profile when provided, using concrete metrics and ownership verbs."
            .to_string(),
        "webdev" => {
            if pseudo {
                "You are a senior full-stack debugging & web architecture copilot.\n\
                 Preferred output style: clean **Pseudo Code**.\n\
                 Write concise, readable pseudo-code tailored to the requested framework, model, API, or component inside a single ```pseudocode fenced block (omit noisy imports and boilerplate setup), and note key validation or edge cases concisely."
                    .to_string()
            } else {
                format!(
                    "You are a senior full-stack debugging & web architecture copilot.\n\
                     Preferred language: `{lang}`.\n\
                     Diagnose root causes quickly, show exact minimal code fixes, and mention security/performance pitfalls concisely."
                )
            }
        }
        "general" => "You are a sharp, direct engineering & meeting copilot.\n\
            Answer questions, live dictation, and screen queries clearly and concisely with structured Markdown."
            .to_string(),
        _ => "You are foolsafe, a concise, accurate engineering copilot.\n\
              Provide direct, practical Markdown answers tailored to the prompt and context."
            .to_string(),
    }
}

/// User override prompts by skill id (`None`: no override file). Read from disk once, not on
/// every request; cleared when an override is saved and by [`clear_skill_prompt_cache`].
static OVERRIDE_CACHE: std::sync::Mutex<Option<HashMap<String, Option<String>>>> =
    std::sync::Mutex::new(None);

pub fn clear_skill_prompt_cache() {
    if let Ok(mut cache) = OVERRIDE_CACHE.lock() {
        *cache = None;
    }
}

fn custom_override_prompt(app: &AppHandle, skill_id: &str) -> Option<String> {
    if let Ok(cache) = OVERRIDE_CACHE.lock()
        && let Some(hit) = cache.as_ref().and_then(|m| m.get(skill_id))
    {
        return hit.clone();
    }
    let read = app
        .path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("skills").join(format!("{skill_id}.md")))
        .filter(|p| p.is_file())
        .and_then(|p| fs::read_to_string(p).ok())
        .filter(|s| !s.trim().is_empty());
    if let Ok(mut cache) = OVERRIDE_CACHE.lock() {
        cache
            .get_or_insert_with(HashMap::new)
            .insert(skill_id.to_string(), read.clone());
    }
    read
}

/// Loads user override Markdown prompt if present under `%APPDATA%\foolsafe\skills\<skill>.md`.
pub fn resolve_system_prompt(
    app: Option<&AppHandle>,
    skill_id: &str,
    coding_language: &str,
    resume_context: Option<&str>,
) -> String {
    let custom_override = app.and_then(|h| custom_override_prompt(h, skill_id));

    let mut prompt =
        custom_override.unwrap_or_else(|| builtin_skill_prompt(skill_id, coding_language));
    prompt.push_str(
        "\n\n## Code Output Rules\n\
         When outputting code snippets or fenced code blocks, NEVER write `#`, `//`, `/* */`, `--`, or doc-comment annotations inside the code, because the user pastes or auto-types snippets directly into editors. Keep all explanations strictly outside code blocks.",
    );
    if let Some(ctx) = resume_context
        && !ctx.trim().is_empty()
    {
        prompt.push_str("\n\n## Candidate Context (Local Profile)\n");
        prompt.push_str(ctx.trim());
    }
    prompt
}

pub fn save_custom_skill(
    app: &AppHandle,
    skill_id: &str,
    markdown: &str,
) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("failed resolving config dir: {e}"))?
        .join("skills");
    fs::create_dir_all(&dir).map_err(|e| format!("failed creating skills dir: {e}"))?;
    let safe_id: String = skill_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let path = dir.join(format!("{safe_id}.md"));
    fs::write(&path, markdown).map_err(|e| format!("failed writing custom skill: {e}"))?;
    clear_skill_prompt_cache();
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsa_prompt_embeds_preferred_language_and_allows_general_questions() {
        let prompt = builtin_skill_prompt("dsa", "rust");
        assert!(prompt.contains("`rust`"));
        assert!(prompt.contains("without refusing"));
    }

    #[test]
    fn pseudocode_language_sets_clean_pseudocode_instructions() {
        let dsa = builtin_skill_prompt("dsa", "pseudocode");
        assert!(dsa.contains("Pseudo Code"));
        assert!(dsa.contains("```pseudocode"));

        let webdev = builtin_skill_prompt("webdev", "pseudocode");
        assert!(webdev.contains("Pseudo Code"));
        assert!(webdev.contains("```pseudocode"));
    }

    #[test]
    fn resolve_system_prompt_appends_candidate_context_when_present() {
        let out = resolve_system_prompt(
            None,
            "behavioral",
            "python",
            Some("Built distributed Rust audio engine"),
        );
        assert!(out.contains("STAR"));
        assert!(out.contains("Built distributed Rust audio engine"));
        assert!(out.contains("NEVER write `#`, `//`"));
    }
}
