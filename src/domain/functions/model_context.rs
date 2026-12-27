//! How much of a prompt a model in Ollama has room for. Ollama cuts one that is
//! longer than the context without a word, so kurama asks for a context that has
//! room for the prompt and the answer, and writes less where the model has none.

use super::ask_prompt::Prompt;
use crate::domain::types::limits::ASK;

pub struct FittedPrompt {
    pub prompt: Prompt,
    /// Not all of the tables or paths are in it that a question can have.
    pub is_cut: bool,
}

/// The prompt that `write` makes with as many characters of the schema as
/// `context` tokens have room for. Without a `context` nobody cuts it.
pub fn fit_prompt(context: Option<usize>, write: impl Fn(usize) -> Prompt) -> FittedPrompt {
    let fits = |prompt: &Prompt| context.is_none_or(|room| needed_tokens(&prompt.text) <= room);
    let mut schema_chars = ASK.schema_chars;
    let mut prompt = write(schema_chars);
    let mut is_cut = false;
    while schema_chars > 0 && !fits(&prompt) {
        schema_chars = schema_chars * 3 / 4;
        prompt = write(schema_chars);
        is_cut = true;
    }
    FittedPrompt { prompt, is_cut }
}

/// The context to ask for, or `None` where the model has no room for the prompt.
pub fn context_for(prompt: &str, of_model: usize) -> Option<usize> {
    let needed = needed_tokens(prompt);
    let asked = needed.next_multiple_of(ASK.context_step).min(of_model);
    (needed <= of_model).then_some(asked)
}

/// The tokens of a prompt and its answer, by a high estimate: a token for two
/// characters, where a name has one for three or four, and two for each character
/// that is not ASCII.
fn needed_tokens(prompt: &str) -> usize {
    let ascii = prompt.chars().filter(char::is_ascii).count();
    let others = prompt.chars().count() - ascii;
    ascii.div_ceil(2) + 2 * others + ASK.answer_tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A prompt that is as long as it may be, after 100 characters of its own.
    fn write(schema_chars: usize) -> Prompt {
        Prompt {
            text: "x".repeat(100 + schema_chars),
            contents: format!("{schema_chars}"),
        }
    }

    #[test]
    fn a_prompt_is_cut_to_the_context_of_the_model_and_not_before() {
        let whole = (100 + ASK.schema_chars) / 2 + ASK.answer_tokens;
        for (context, contents, is_cut) in [
            (None, "20000", false),
            (Some(whole), "20000", false),
            (Some(whole - 1), "15000", true),
            // Two steps less than all, and a third where it is one token short.
            (Some(50 + 11_250 / 2 + 2048), "11250", true),
            (Some(50 + 11_250 / 2 + 2047), "8437", true),
            // Nothing is left to leave out.
            (Some(1000), "0", true),
        ] {
            let fitted = fit_prompt(context, write);
            let found = (fitted.prompt.contents.as_str(), fitted.is_cut);
            assert_eq!(found, (contents, is_cut), "{context:?}");
        }
    }

    #[test]
    fn the_context_has_room_for_the_prompt_and_the_answer() {
        // 2048 tokens for the answer, and one for two letters.
        assert_eq!(context_for(&"x".repeat(4096), 131_072), Some(4096));
        assert_eq!(context_for(&"x".repeat(4097), 131_072), Some(8192));
        // As much as the model has, where a step is more than that.
        assert_eq!(context_for(&"x".repeat(4097), 6000), Some(6000));
        assert_eq!(context_for(&"x".repeat(4096), 4096), Some(4096));
        assert_eq!(context_for(&"x".repeat(4097), 4096), None);
        // Japanese is four times as long.
        assert_eq!(context_for(&"表".repeat(1024), 4096), Some(4096));
        assert_eq!(context_for(&"表".repeat(1025), 4096), None);
    }
}
