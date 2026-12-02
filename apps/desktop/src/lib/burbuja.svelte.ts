// Modo burbuja (ventana principal): recibe las capturas que toma la app de escritorio
// (atajos globales o menú del ícono de la bandeja) y las preguntas escritas en la
// burbuja, las responde con el asistente en la conversación de la burbuja y le manda
// a la burbuja (y a la marca del modo ninja) los mensajes mientras llegan.
//
// La conversación sigue (capturas y preguntas se suman) hasta que se pide una nueva
// con el atajo (por defecto Alt+Shift+R).

import { chat } from './chat.svelte';
import { ajustes } from './ajustes.svelte';
import { inTauri } from './backend';
import { t } from './i18n.svelte';

/** Mensaje tal como se ve en la burbuja. */
export type MensajeBurbuja = { rol: 'usuario' | 'asistente'; texto: string; captura?: boolean };
export type EstadoBurbuja = { mensajes: MensajeBurbuja[]; ocupado: boolean; error: string | null; ninja?: boolean };

/** La burbuja muestra solo los últimos mensajes (los demás están en «Abrir en Nativo»). */
const MAX_MENSAJES = 30;
const CLAVE_CONV = 'iaqsb.burbuja.conversacion';

export function instruccionBurbuja(): string {
  return t(
    'Resuelve lo que se ve en la captura. Empieza con la respuesta (el resultado o la opción correcta) y después explica en pocas líneas cómo se obtiene. Si es un problema que Nativo resuelve, usa sus herramientas para comprobar el resultado.'
  );
}

/** Conversación del chat que pertenece a la burbuja (null = la próxima empieza una nueva). */
let idConv: string | null = leerConv();

function leerConv(): string | null {
  try {
    return localStorage.getItem(CLAVE_CONV);
  } catch {
    return null;
  }
}

function fijarConv(id: string | null) {
  idConv = id;
  try {
    if (id) localStorage.setItem(CLAVE_CONV, id);
    else localStorage.removeItem(CLAVE_CONV);
  } catch {
    /* sin almacenamiento */
  }
}

/** Los mensajes del chat como texto para la burbuja (sin las instrucciones de las capturas). */
function estadoBurbuja(): EstadoBurbuja {
  if (!idConv || chat.id !== idConv) return { mensajes: [], ocupado: false, error: null };
  const instruccion = (ajustes.burbujaPrompt.trim() || instruccionBurbuja()).trim();
  const mensajes: MensajeBurbuja[] = [];
  for (const m of chat.mensajes) {
    const texto = m.partes
      .filter((p) => p.tipo === 'texto')
      .map((p) => (p as { texto: string }).texto)
      .join('\n\n')
      .trim();
    if (m.rol === 'usuario') {
      const captura = m.partes.some((p) => p.tipo === 'adjuntos');
      mensajes.push({ rol: 'usuario', texto: texto === instruccion ? '' : texto, captura });
    } else if (m.rol === 'asistente') {
      const herr = m.partes.some((p) => p.tipo === 'herramienta' && (p as { estado?: string }).estado !== 'listo');
      mensajes.push({ rol: 'asistente', texto: texto || (herr && chat.ocupado ? t('Resolviendo con Nativo…') : '') });
    }
  }
  return { mensajes: mensajes.slice(-MAX_MENSAJES), ocupado: chat.ocupado, error: chat.error };
}

let invocar: ((cmd: string, args?: Record<string, unknown>) => Promise<unknown>) | null = null;

function empujar(cambios: Partial<EstadoBurbuja> = {}) {
  void invocar?.('burbuja_chat', { estado: { ...estadoBurbuja(), ...cambios } });
}

/** Aplica los ajustes del modo burbuja en la app de escritorio. Devuelve el error, si lo hay. */
export async function configurarBurbuja(): Promise<string | null> {
  if (!inTauri || !invocar) return null;
  try {
    await invocar('burbuja_config', {
      activa: ajustes.burbuja,
      atajos: { completa: ajustes.atajoCompleta, recorte: ajustes.atajoRecorte, chat: ajustes.atajoChat, nueva: ajustes.atajoNueva },
      ninja: ajustes.burbujaNinja
    });
    return null;
  } catch (e) {
    return String(e);
  }
}

/** Deja el chat en la conversación de la burbuja (la retoma o empieza una). */
async function asegurarConversacion() {
  if (chat.modo === 'creador') await chat.salirCreador();
  if (idConv && chat.id !== idConv) {
    if (chat.ocupado) chat.detener();
    await chat.abrirConversacion(idConv);
  }
  if (!idConv || chat.id !== idConv) {
    // no se pudo abrir (se borró) o no había: una nueva
    if (chat.mensajes.length || chat.ocupado) chat.nueva();
    fijarConv(chat.id);
  }
}

/** Pregunta en la conversación de la burbuja y le manda los mensajes mientras llega la respuesta. */
async function preguntar(texto: string, png?: string) {
  if (!chat.tieneClave) {
    empujar({ ocupado: false, error: t('Conecta un modelo de IA en Ajustes → Inteligencia artificial.') });
    return;
  }
  await asegurarConversacion();
  if (chat.ocupado) {
    chat.detener();
    // espera a que termine la respuesta que se detuvo (como mucho 5 s)
    for (let i = 0; i < 100 && chat.ocupado; i++) await new Promise((r) => setTimeout(r, 50));
  }
  if (png) await chat.adjuntarPegada(b64Blob(png));
  const reloj = setInterval(() => empujar(), 350);
  try {
    await chat.enviar(texto);
  } finally {
    clearInterval(reloj);
  }
  empujar({ ocupado: false });
}

function b64Blob(b64: string): Blob {
  const bin = atob(b64);
  const a = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) a[i] = bin.charCodeAt(i);
  return new Blob([a], { type: 'image/png' });
}

/** En la ventana principal: escucha las capturas y las preguntas, y aplica los ajustes guardados. */
export async function iniciarBurbuja() {
  if (!inTauri) return;
  const { invoke } = await import('@tauri-apps/api/core');
  const { listen } = await import('@tauri-apps/api/event');
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  if (getCurrentWindow().label !== 'main') return;
  invocar = invoke;
  await listen<{ png: string }>('burbuja-captura', (e) => void preguntar(ajustes.burbujaPrompt.trim() || instruccionBurbuja(), e.payload.png));
  await listen<{ texto: string }>('burbuja-pregunta', (e) => void preguntar(e.payload.texto));
  await listen('burbuja-nueva', () => {
    if (idConv && chat.id === idConv && chat.ocupado) chat.detener();
    fijarConv(null);
    empujar();
  });
  await listen('burbuja-abrir-chat', async () => {
    if (idConv && chat.id !== idConv) await chat.abrirConversacion(idConv);
    chat.abrir();
  });
  await configurarBurbuja();
  empujar();
}
