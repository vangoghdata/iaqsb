import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import Burbuja from './components/Burbuja.svelte';
import { seleccionarAlEntrar } from './lib/seleccion';
import { iniciarBurbuja } from './lib/burbuja.svelte';

// la ventana del modo burbuja (app de escritorio) muestra solo la respuesta
const tauri = (window as any).__TAURI_INTERNALS__;
const esBurbuja = !!tauri && tauri.metadata?.currentWindow?.label === 'burbuja';

let app: unknown;
if (esBurbuja) {
  app = mount(Burbuja, { target: document.getElementById('app')! });
} else {
  seleccionarAlEntrar();
  app = mount(App, { target: document.getElementById('app')! });
  void iniciarBurbuja();
}

export default app;
