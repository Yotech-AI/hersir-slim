import { useState } from 'react';
import { errorText } from '../api';
import { focusBox } from '../bus';
import { clearChat } from '../store';
import { Dialog } from './Dialog';

export function ClearChat({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} title="Clear the chat?" className="narrow">
      <ClearChatBody onClose={onClose} />
    </Dialog>
  );
}

function ClearChatBody({ onClose }: { onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <div className="form">
      <p className="dialog-text">
        The screen is emptied and the Chief and the coordinators start fresh sessions. Projects, jobs and the Chief’s memory
        stay. Cleared messages can still be found with search.
      </p>
      {problem && (
        <p className="form-problem" role="alert">
          {problem}
        </p>
      )}
      <div className="form-actions">
        <button type="button" className="btn quiet" data-autofocus onClick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          className="btn danger"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            clearChat().then(
              () => {
                onClose();
                focusBox.emit();
              },
              (error) => {
                setProblem(errorText(error));
                setBusy(false);
              },
            );
          }}
        >
          {busy ? 'Clearing…' : 'Clear chat'}
        </button>
      </div>
    </div>
  );
}
