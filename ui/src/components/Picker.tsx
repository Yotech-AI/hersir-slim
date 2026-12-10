import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Check, ChevronDown, ChevronRight } from 'lucide-react';
import { focusBox } from '../bus';
import { effortLabel } from '../format';
import { pickChief, useStore } from '../store';
import type { Chief, Model, Provider } from '../types';
import { InlineCode, ProviderBadge } from './bits';

const NONE: Provider[] = [];

/** A CLI lists its current models by a short name and its older ones by their full id: those go behind "More models". */
const isOlder = (model: Model) => model.value.startsWith('claude-');

/** What the Chief runs on, as a pill in the text box; opens the list of providers and their models. */
export function Picker() {
  const chief = useStore((s) => s.app?.chief);
  const providers = useStore((s) => s.app?.providers) ?? NONE;
  const [open, setOpen] = useState(false);
  const [unfolded, setUnfolded] = useState<string | null>(null);
  const [more, setMore] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const pill = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);

  const current = providers.find((p) => p.id === chief?.provider);
  const model = current?.models.find((m) => m.value === chief?.model);
  const usable = providers.filter((p) => p.usable);

  const close = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus) pill.current?.focus();
  }, []);

  // Opening puts the keyboard on what is picked now.
  useLayoutEffect(() => {
    if (!open) return;
    const root = panel.current;
    if (!root) return;
    const picked = root.querySelector<HTMLElement>('.model[aria-checked="true"]') ?? root.querySelector<HTMLElement>('[data-nav]');
    picked?.focus();
    picked?.scrollIntoView({ block: 'nearest' });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (!wrap.current?.contains(event.target as Node)) close(false);
    };
    document.addEventListener('pointerdown', outside, true);
    return () => document.removeEventListener('pointerdown', outside, true);
  }, [open, close]);

  if (!chief) return <div className="pill-space" />;

  const toggle = () => {
    setUnfolded(null);
    // An older model that is picked must be in view when the list opens.
    setMore(model ? isOlder(model) : false);
    setOpen((was) => !was);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    const step =
      event.key === 'ArrowDown' || event.key === 'ArrowRight' ? 1 : event.key === 'ArrowUp' || event.key === 'ArrowLeft' ? -1 : 0;
    if (!step && event.key !== 'Home' && event.key !== 'End') return;
    const items = Array.from(panel.current?.querySelectorAll<HTMLElement>('[data-nav]:not(:disabled)') ?? []);
    if (!items.length) return;
    event.preventDefault();
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? items.length - 1 : (at + step + items.length) % items.length;
    items[next].focus();
    items[next].scrollIntoView({ block: 'nearest' });
  };

  const choose = (provider: Provider, picked: Model | null) => {
    const keep = provider.id === chief.provider && chief.effort && picked?.efforts?.includes(chief.effort) ? chief.effort : null;
    void pickChief(provider.id, picked?.value ?? null, keep);
    setOpen(false);
    focusBox.emit();
  };

  const shown = unfolded ?? chief.provider;

  return (
    <div
      className="picker"
      ref={wrap}
      onBlur={(event) => {
        if (open && event.relatedTarget && !wrap.current?.contains(event.relatedTarget as Node)) close(false);
      }}
    >
      <button
        type="button"
        className="pill"
        ref={pill}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`The Chief runs on ${current?.name ?? chief.provider}, ${model?.name ?? chief.model ?? 'default'}. Change it`}
        onClick={toggle}
        onKeyDown={(event) => {
          if (!open && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) {
            event.preventDefault();
            toggle();
          }
        }}
      >
        <ProviderBadge id={chief.provider} />
        <span className="pill-text">
          {current?.name ?? chief.provider}
          <span className="sep"> · </span>
          {model?.name ?? chief.model ?? 'default'}
          {chief.effort && (
            <span className="pill-effort">
              <span className="sep"> · </span>
              {effortLabel(chief.effort).toLowerCase()}
            </span>
          )}
        </span>
        <ChevronDown size={14} className="pill-chevron" />
      </button>

      {open && (
        <div className="pop picker-pop" ref={panel} role="dialog" aria-label="What the Chief runs on" onKeyDown={onKeyDown}>
          {providers.map((provider) => {
            const isShown = provider.usable && provider.id === shown;
            const foldable = provider.usable && usable.length > 1;
            const head = (
              <>
                <ProviderBadge id={provider.id} quiet={!provider.usable} />
                <span className="prov-name">{provider.name}</span>
                {!provider.usable && (
                  <span className="prov-note">
                    <InlineCode text={provider.note ?? (provider.found ? 'Not usable' : 'Not found on this computer')} />
                  </span>
                )}
                {foldable && <ChevronRight size={14} className={isShown ? 'fold open' : 'fold'} />}
              </>
            );
            const newer = provider.models.filter((m) => !isOlder(m));
            const older = provider.models.filter(isOlder);
            const row = (m: Model) => (
              <ModelRows key={m.value} provider={provider} model={m} chief={chief} onPick={() => choose(provider, m)} />
            );
            return (
              <section key={provider.id} className={provider.usable ? 'prov' : 'prov off'} aria-label={provider.name}>
                {foldable ? (
                  <button type="button" className="prov-head" data-nav aria-expanded={isShown} onClick={() => setUnfolded(provider.id)}>
                    {head}
                  </button>
                ) : (
                  <div className="prov-head">{head}</div>
                )}
                {isShown && (
                  <div className="models" role="radiogroup" aria-label={`${provider.name} models`}>
                    <ModelRow
                      name="Default"
                      description="Whatever the CLI itself is set to"
                      checked={provider.id === chief.provider && chief.model === null}
                      onPick={() => choose(provider, null)}
                    />
                    {newer.map(row)}
                    {older.length > 0 && (
                      <>
                        <button type="button" className="more-models" data-nav aria-expanded={more} onClick={() => setMore((was) => !was)}>
                          <ChevronRight size={14} className={more ? 'fold open' : 'fold'} />
                          More models
                          <span className="more-count">{older.length}</span>
                        </button>
                        {more && older.map(row)}
                      </>
                    )}
                  </div>
                )}
              </section>
            );
          })}
          {!providers.length && <p className="pop-empty">No coding CLI was found on this computer.</p>}
        </div>
      )}
    </div>
  );
}

/** A model, and under it its effort levels while it is the one picked. */
function ModelRows({ provider, model, chief, onPick }: { provider: Provider; model: Model; chief: Chief; onPick: () => void }) {
  const checked = provider.id === chief.provider && chief.model === model.value;
  return (
    <>
      <ModelRow name={model.name} description={model.description ?? ''} checked={checked} onPick={onPick} />
      {checked && !!model.efforts?.length && (
        <div className="efforts">
          <span className="efforts-label" id="efforts-label">
            Effort
          </span>
          <div className="efforts-levels" role="radiogroup" aria-labelledby="efforts-label">
            {[null, ...model.efforts].map((effort) => (
              <button
                key={effort ?? 'default'}
                type="button"
                className="effort"
                role="radio"
                data-nav
                aria-checked={chief.effort === effort ? 'true' : 'false'}
                onClick={() => void pickChief(provider.id, model.value, effort)}
              >
                {effort ? effortLabel(effort) : 'Default'}
              </button>
            ))}
          </div>
        </div>
      )}
    </>
  );
}

function ModelRow({ name, description, checked, onPick }: { name: string; description: string; checked: boolean; onPick: () => void }) {
  return (
    <button type="button" className="model" role="radio" data-nav aria-checked={checked ? 'true' : 'false'} onClick={onPick}>
      <span className="model-text">
        <span className="model-name">{name}</span>
        {description && <span className="model-desc">{description}</span>}
      </span>
      {checked && <Check size={16} className="model-check" />}
    </button>
  );
}
