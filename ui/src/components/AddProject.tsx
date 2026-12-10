import { useState, type FormEvent } from 'react';
import { errorText } from '../api';
import { addProject, useStore } from '../store';
import { Dialog } from './Dialog';

export function AddProject({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} title="Add project" className="narrow">
      <AddProjectForm onClose={onClose} />
    </Dialog>
  );
}

function AddProjectForm({ onClose }: { onClose: () => void }) {
  const home = useStore((s) => s.app?.settings.projects_in[0]) ?? '~';
  const [repo, setRepo] = useState('');
  const [folder, setFolder] = useState('');
  const [create, setCreate] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!folder.trim() || busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await addProject(folder.trim(), repo.trim(), create);
      onClose();
    } catch (error) {
      setProblem(errorText(error));
      setBusy(false);
    }
  };

  return (
    <form className="form" onSubmit={submit}>
      <label className="field">
        <span className="field-label">Repository</span>
        <input
          data-autofocus
          type="text"
          value={repo}
          onChange={(event) => setRepo(event.target.value)}
          placeholder="git@github.com:acme/shop-web.git"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
        />
        <span className="field-hint">
          {create ? 'The remote the new project is connected to.' : 'Leave empty when the folder is already a checkout.'}
        </span>
      </label>

      <label className="field">
        <span className="field-label">Folder</span>
        <input
          type="text"
          value={folder}
          onChange={(event) => setFolder(event.target.value)}
          placeholder={`${home}/shop-web`}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          required
        />
        <span className="field-hint">
          {create
            ? 'Made new, with a first commit that holds hersir.md.'
            : 'When it does not exist yet, the repository is cloned there.'}
        </span>
      </label>

      <label className="switch-row">
        <input type="checkbox" role="switch" className="switch" checked={create} onChange={(event) => setCreate(event.target.checked)} />
        <span>
          <span className="switch-label">Start from zero</span>
          <span className="field-hint">A new, empty project instead of an existing repository.</span>
        </span>
      </label>

      {problem && (
        <p className="form-problem" role="alert">
          {problem}
        </p>
      )}

      <div className="form-actions">
        <button type="button" className="btn quiet" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="btn primary" disabled={!folder.trim() || busy}>
          {busy ? 'Adding…' : 'Add project'}
        </button>
      </div>
    </form>
  );
}
