import { memo } from "react";
import type { Item } from "../../api";
import { strings } from "../../strings";

type Question = Extract<Item, { kind: "question" }>;

/** What Claude asked, with its choices and, once answered, what was picked. */
export const QuestionItem = memo(function QuestionItem({ prompts, answered, answers }: Pick<Question, "prompts" | "answered" | "answers">) {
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
          {answers?.[prompt.question] && <div className="q-done">{strings.chat.answeredWith(answers[prompt.question])}</div>}
        </div>
      ))}
      {answered && !prompts.some((prompt) => answers?.[prompt.question]) && <div className="q-done">{strings.chat.answered}</div>}
    </div>
  );
});
