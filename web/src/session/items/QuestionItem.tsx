import { memo } from "react";
import type { Item } from "../../api";
import { strings } from "../../strings";

type Question = Extract<Item, { kind: "question" }>;

/** What Claude asked, with its choices. Answering happens in the terminal. */
export const QuestionItem = memo(function QuestionItem({ prompts, answered }: Pick<Question, "prompts" | "answered">) {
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
        </div>
      ))}
      {answered && <div className="q-done">{strings.chat.answered}</div>}
    </div>
  );
});
