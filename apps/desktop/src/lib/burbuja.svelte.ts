// Modo burbuja (ventana principal): recibe la captura que toma la app de escritorio
// (atajo global o menú del ícono de la bandeja), se la pasa al asistente en una
// conversación nueva y manda el texto de la respuesta a la burbuja mientras llega.

import { chat } from './chat.svelte';
import { ajustes } from './ajustes.svelte';
import { inTauri } from './backend';
import { t } from './i18n.svelte';

export const ATAJO_BURBUJA = 'Alt+Shift+Q';

export function instruccionBurbuja(): string {
  return t(
    'Resuelve lo que se ve en la captura. Empieza con la respuesta (el resultado o la opción correcta) y después explica en pocas líneas cómo se obtiene. Si es un problema que Nativo resuelve, usa sus herramientas para comprobar el resultado.'
  );
}

/** Texto de la última respuesta del asistente (lo que va en la burbuja). */
function textoRespuesta(): string {
  for (let i = chat.mensajes.length - 1; i >= 0; i--) {
    const m = chat.mensajes[i];
    if (m.rol !== 'asistente') continue;
    const txt = m.partes
      .filter((p) => p.tipo === 'texto')
      .map((p) => (p as { texto: string }).texto)
      .join('\n\n')
      .trim();
    if (txt) return txt;
    const herr = m.partes.find((p) => p.tipo === 'herramienta' && (p as any).estado !== 'listo');
    return herr ? t('Resolviendo con Nativo…') : '';
  }
  return '';
}

function b64Blob(b64: string): Blob {
  const bin = atob(b64);
  const a = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) a[i] = bin.charCodeAt(i);
  return new Blob([a], { type: 'image/png' });
}

let invocar: ((cmd: string, args?: Record<string, unknown>) => Promise<unknown>) | null = null;

/** Aplica los ajustes del modo burbuja en la app de escritorio. Devuelve el error, si lo hay. */
export async function configurarBurbuja(): Promise<string | null> {
  if (!inTauri || !invocar) return null;
  try {
    await invocar('burbuja_config', { activa: ajustes.burbuja, atajo: ajustes.burbujaAtajo || '', region: ajustes.burbujaRegion, ninja: ajustes.burbujaNinja });
    return null;
  } catch (e) {
    return String(e);
  }
}

async function responder(png: string) {
  const enviar = (texto: string, listo: boolean, error?: string) => invocar?.('burbuja_respuesta', { texto, listo, error: error ?? null });
  if (!chat.tieneClave) {
    await enviar('', true, t('Conecta un modelo de IA en Ajustes → Inteligencia artificial.'));
    return;
  }
  if (chat.ocupado) chat.detener();
  chat.nueva();
  await chat.adjuntarPegada(b64Blob(png));
  const reloj = setInterval(() => void enviar(textoRespuesta(), false), 350);
  try {
    await chat.enviar(ajustes.burbujaPrompt.trim() || instruccionBurbuja());
  } finally {
    clearInterval(reloj);
  }
  const texto = textoRespuesta();
  if (chat.error && !texto) await enviar('', true, chat.error);
  else await enviar(texto || t('El asistente no respondió.'), true);
}

/** En la ventana principal: escucha las capturas y aplica los ajustes guardados. */
export async function iniciarBurbuja() {
  if (!inTauri) return;
  const { invoke } = await import('@tauri-apps/api/core');
  const { listen } = await import('@tauri-apps/api/event');
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  if (getCurrentWindow().label !== 'main') return;
  invocar = invoke;
  await listen<{ png: string }>('burbuja-captura', (e) => void responder(e.payload.png));
  await listen('burbuja-abrir-chat', () => chat.abrir());
  await configurarBurbuja();
}
