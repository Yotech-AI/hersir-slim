import { useState } from 'react';
import { answerQuestion, useStore } from '../store';
import type { Question } from '../types';

const NONE: Question[] = [];

/** A CLI's own permission question, shown here with the CLI's own choices. */
export function Questions() {
  const questions = useStore((s) => s.app?.questions) ?? NONE;
  if (!questions.length) return null;
  return (
    <div className="questions">
      {questions.length > 1 && <p className="questions-count">{questions.length} questions wait for your answer</p>}
      {questions.map((question) => (
        <QuestionCard key={question.id} question={question} />
      ))}
    </div>
  );
}

function QuestionCard({ question }: { question: Question }) {
  const [sent, setSent] = useState(false);
  const answer = (allow: boolean, always: boolean) => {
    setSent(true);
    void answerQuestion(question.id, allow, always).finally(() => setSent(false));
  };
  return (
    <section className="question" aria-label={`${question.who} asks to use ${question.tool}`}>
      <p className="question-who">
        <span className="dot dot-asks" aria-hidden="true" />
        <span>
          <strong>{question.who}</strong> asks to use <strong>{question.tool}</strong>
        </span>
      </p>
      <pre className="question-what">{question.description}</pre>
      <div className="question-choices">
        <button type="button" className="btn primary" disabled={sent} onClick={() => answer(true, false)}>
          Allow
        </button>
        {question.can_always && (
          <button type="button" className="btn" disabled={sent} onClick={() => answer(true, true)}>
            Always allow
          </button>
        )}
        <button type="button" className="btn quiet" disabled={sent} onClick={() => answer(false, false)}>
          Deny
        </button>
      </div>
    </section>
  );
}
