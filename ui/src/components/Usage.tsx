import { useEffect, useState } from 'react';
import { api, errorText } from '../api';
import { ROLE_LABEL, ROLE_ORDER, cost, exactNumber, minutes, tokens } from '../format';
import type { Usage as UsageData, UsageRow } from '../types';
import { Dialog } from './Dialog';

const PART_OF = 'Part of the role that started them';

const PERIODS = [
  { id: 'today', label: 'Today' },
  { id: '7', label: '7 days' },
  { id: '30', label: '30 days' },
  { id: 'all', label: 'All' },
] as const;

type Period = (typeof PERIODS)[number]['id'];

function range(period: Period): { from: number; to: number } {
  const to = Date.now();
  if (period === 'all') return { from: 0, to };
  if (period === 'today') {
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    return { from: start.getTime(), to };
  }
  return { from: to - Number(period) * 86_400_000, to };
}

export function Usage({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Dialog open={open} onClose={onClose} title="Usage" className="wide">
      <UsageBody />
    </Dialog>
  );
}

function Tokens({ n }: { n: number }) {
  return <span title={`${exactNumber(n)} tokens`}>{tokens(n)}</span>;
}

function UsageBody() {
  const [period, setPeriod] = useState<Period>('today');
  const [data, setData] = useState<UsageData | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    const abort = new AbortController();
    const { from, to } = range(period);
    setLoading(true);
    api<UsageData>(`usage?from=${from}&to=${to}`, { signal: abort.signal }).then(
      (answer) => {
        setData(answer);
        setProblem(null);
        setLoading(false);
      },
      (error) => {
        if ((error as Error).name === 'AbortError') return;
        setProblem(errorText(error));
        setLoading(false);
      },
    );
    return () => abort.abort();
  }, [period]);

  // Rows grouped by project, in the order the program gave the projects, roles in a fixed order.
  const groups: { project: string; rows: UsageRow[] }[] = [];
  for (const row of data?.rows ?? []) {
    let group = groups.find((g) => g.project === row.project);
    if (!group) groups.push((group = { project: row.project, rows: [] }));
    group.rows.push(row);
  }
  for (const group of groups) group.rows.sort((a, b) => ROLE_ORDER.indexOf(a.role) - ROLE_ORDER.indexOf(b.role));
  const anyUnmeasured = data?.rows.some((r) => !r.measured) ?? false;
  const anyCostless = data?.rows.some((r) => r.measured && r.cost === null && r.role !== 'sub-agents') ?? false;
  const anySubAgents = data?.rows.some((r) => r.role === 'sub-agents') ?? false;

  return (
    <div className="usage">
      <div className="segments" role="radiogroup" aria-label="Period">
        {PERIODS.map((p, i) => (
          <label key={p.id} className="segment">
            <input
              type="radio"
              name="usage-period"
              value={p.id}
              checked={period === p.id}
              onChange={() => setPeriod(p.id)}
              data-autofocus={i === 0 ? '' : undefined}
            />
            <span>{p.label}</span>
          </label>
        ))}
      </div>

      {problem ? (
        <p className="form-problem" role="alert">
          {problem}
        </p>
      ) : (
        <div className={loading && data ? 'table-wrap usage-table stale' : 'table-wrap usage-table'}>
          <table>
            <thead>
              <tr>
                <th scope="col">Project</th>
                <th scope="col">Role</th>
                <th scope="col" className="num">Time</th>
                <th scope="col" className="num">Tokens in</th>
                <th scope="col" className="num" title="The part of the tokens in that came from the provider's cache">From cache</th>
                <th scope="col" className="num">Tokens out</th>
                <th scope="col" className="num">Cost</th>
              </tr>
            </thead>
            <tbody>
              {groups.map((group) =>
                group.rows.map((row, i) => (
                  <tr key={`${row.project}/${row.role}`} className={i === 0 ? 'first' : undefined}>
                    <th scope="row" className="usage-project" title={row.project}>
                      {i === 0 ? row.project : <span className="sr-only">{row.project}</span>}
                    </th>
                    <td>{ROLE_LABEL[row.role] ?? row.role}</td>
                    <td className="num">{row.minutes === null ? <span className="none" title={PART_OF}>–</span> : minutes(row.minutes)}</td>
                    {row.measured ? (
                      <>
                        <td className="num"><Tokens n={row.input} /></td>
                        <td className="num"><Tokens n={row.cached} /></td>
                        <td className="num"><Tokens n={row.output} /></td>
                        <td className="num">{row.cost === null ? <span className="none" title={row.role === 'sub-agents' ? PART_OF : 'The CLI gave no cost'}>–</span> : cost(row.cost)}</td>
                      </>
                    ) : (
                      <td className="num unmeasured" colSpan={4}>
                        not measured
                      </td>
                    )}
                  </tr>
                )),
              )}
              {data && !groups.length && (
                <tr>
                  <td colSpan={7} className="usage-empty">
                    Nothing ran in this period.
                  </td>
                </tr>
              )}
              {!data && (
                <tr>
                  <td colSpan={7} className="usage-empty">
                    &nbsp;
                  </td>
                </tr>
              )}
            </tbody>
            {data && groups.length > 0 && (
              <tfoot>
                <tr>
                  <th scope="row">Total</th>
                  <td>{data.totals.runs === 1 ? '1 run' : `${exactNumber(data.totals.runs)} runs`}</td>
                  <td className="num">{minutes(data.totals.minutes ?? 0)}</td>
                  <td className="num"><Tokens n={data.totals.input} /></td>
                  <td className="num"><Tokens n={data.totals.cached} /></td>
                  <td className="num"><Tokens n={data.totals.output} /></td>
                  <td className="num">{data.totals.cost === null ? '–' : cost(data.totals.cost)}</td>
                </tr>
              </tfoot>
            )}
          </table>
        </div>
      )}

      <p className="usage-foot">
        Time is how long the sessions ran. Cost is your CLI’s own figure at API prices; on a subscription it is not what you pay.
        {anyUnmeasured && ' “Not measured” means the CLI reported no numbers for those runs.'}
        {anySubAgents && ' Sub-agents’ time and cost are part of the role that started them.'}
        {anyCostless && ' A dash under Cost means the CLI gave no cost; the total leaves those out.'}
      </p>
    </div>
  );
}
