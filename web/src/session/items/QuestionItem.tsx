import { memo } from "react";
import type { Item } from "../../api";
import { strings } from "../../strings";

type Question = Extract<Item, { kind: "question" }>;

/** Claude keys the answers by the question, Codex by its id. */
export const QuestionItem = memo(function QuestionItem({ prompts, answered, answers }: Pick<Question, "prompts" | "answered" | "answers">) {
  const answer = (prompt: Question["prompts"][number]) => {
    const key = prompt.id ?? prompt.question;
    return answers && Object.hasOwn(answers, key) ? answers[key] : "";
  };
  return (
    <div className={answered ? "item-question answered" : "item-question"}>
      {prompts.map((prompt, index) => (
        <div key={index}>
          <div className="q-text">{prompt.question}</div>
          <ul>
            {prompt.options.map((option, n) => (
              <li key={n}>
                <span className="q-label">{option.label}</span>
                {option.description && <span className="q-desc">{option.description}</span>}
              </li>
            ))}
          </ul>
          {answer(prompt) && <div className="q-done">{strings.chat.answeredWith(answer(prompt))}</div>}
        </div>
      ))}
      {answered && !prompts.some(answer) && <div className="q-done">{strings.chat.answered}</div>}
    </div>
  );
});
