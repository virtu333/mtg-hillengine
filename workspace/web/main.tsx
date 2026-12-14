import { createRoot } from 'react-dom/client';
import { App } from './App.tsx';
import 'mana-font/css/mana.min.css';
import './styles.css';

createRoot(document.getElementById('root')!).render(<App />);
