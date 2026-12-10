import { createRoot } from 'react-dom/client';
import { App } from './App';
import { enter, hasCode } from './api';
import { start } from './store';
import './styles.css';

// Ask the program for everything before React has drawn anything: the shell paints without waiting for it.
// A page opened by `hersir-slim open` first trades its one-time code for the key.
if (hasCode()) void enter().then(start);
else start();

// A new code or key in the address of a page that is already open.
window.addEventListener('hashchange', () => {
  if (hasCode()) void enter().then(start);
  else if (/[#&]t=/.test(location.hash)) start();
});

createRoot(document.getElementById('root')!).render(<App />);
