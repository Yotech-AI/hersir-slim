import { createRoot } from 'react-dom/client';
import { App } from './App';
import { start } from './store';
import './styles.css';

// Ask the program for everything before React has drawn anything: the shell paints without waiting for it.
start();

// A new key in the address of a page that is already open.
window.addEventListener('hashchange', () => {
  if (/[#&]t=/.test(location.hash)) start();
});

createRoot(document.getElementById('root')!).render(<App />);
