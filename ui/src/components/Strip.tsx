import { ChartNoAxesColumn, Eraser, Plus } from 'lucide-react';
import { mention, openDialog } from '../bus';
import { STATUS_LABEL } from '../format';
import { useStore } from '../store';
import type { Project, Provider } from '../types';
import { Mark, ProviderBadge, StatusDot } from './bits';

const NO_PROVIDERS: Provider[] = [];

function runsOn(project: Project, providers: Provider[]): string {
  const provider = providers.find((p) => p.id === project.provider);
  const model = provider?.models.find((m) => m.value === project.model)?.name ?? project.model ?? 'default';
  return `${provider?.name ?? project.provider} · ${model}`;
}

/** The side strip: the projects and their state. A click names the project in the text box; it opens nothing. */
export function Strip() {
  const projects = useStore((s) => s.app?.projects);
  const providers = useStore((s) => s.app?.providers) ?? NO_PROVIDERS;

  return (
    <aside className="strip" aria-label="Projects">
      <div className="strip-head">
        <Mark size={17} />
        <span>Hersir Slim</span>
      </div>

      <div className="strip-list">
        {projects?.map((project) => (
          <button
            key={project.id}
            type="button"
            className="project"
            title={`Name ${project.name} in your message\n${project.folder}`}
            onClick={() => mention.emit(project.name)}
          >
            <StatusDot status={project.status} />
            <span className="project-text">
              <span className="project-name">{project.name}</span>
              <span className="project-status">
                {STATUS_LABEL[project.status] ?? project.status}
                {project.warnings.length > 0 && (
                  <span className="project-warning" title={project.warnings.join('\n')}>
                    {' '}
                    · check hersir.md
                  </span>
                )}
              </span>
            </span>
            <ProviderBadge id={project.provider} name={runsOn(project, providers)} />
          </button>
        ))}
        {projects && projects.length === 0 && <p className="strip-empty">No projects yet.</p>}
        <button type="button" className="strip-action" onClick={() => openDialog.emit('add')}>
          <Plus size={16} />
          Add project
        </button>
      </div>

      <div className="strip-foot">
        <button type="button" className="strip-action" onClick={() => openDialog.emit('usage')}>
          <ChartNoAxesColumn size={16} />
          Usage
        </button>
        <button type="button" className="strip-action" onClick={() => openDialog.emit('clear')}>
          <Eraser size={16} />
          Clear chat
        </button>
      </div>
    </aside>
  );
}
