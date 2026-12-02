<script lang="ts">
  // La burbuja del modo burbuja: una ventana pequeña junto al reloj con la conversación
  // de las capturas. Se puede seguir escribiendo; las capturas y las preguntas se suman
  // a la misma conversación hasta que se pide una nueva. No hace ruido ni abre la
  // ventana principal.
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Markdown from './chat/Markdown.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { EstadoBurbuja } from '../lib/burbuja.svelte';

  let estado = $state<EstadoBurbuja>({ mensajes: [], ocupado: false, error: null });
  let texto = $state('');
  let copiado = $state(false);
  let campo: HTMLTextAreaElement | undefined = $state();
  let cuerpo: HTMLElement | undefined = $state();

  // colores y transparencia del modo ninja (Ajustes → Modo burbuja), leídos de los ajustes guardados
  type Estilo = { op: number; fondo: string; letra: string; opLetra: number; atajos: Record<string, string> };
  let estilo = $state<Estilo>(leerEstilo());
  function leerEstilo(): Estilo {
    const atajos = { completa: 'Alt+Shift+Q', recorte: 'Alt+Shift+W', chat: 'Alt+Shift+Space', nueva: 'Alt+Shift+R' };
    try {
      const v = JSON.parse(localStorage.getItem('iaqsb.ajustes') ?? '{}') ?? {};
      return {
        op: typeof v.ninjaOpacidad === 'number' ? Math.min(0.95, Math.max(0, v.ninjaOpacidad)) : 0.72,
        fondo: v.ninjaFondo || '',
        letra: v.ninjaLetra || '',
        opLetra: typeof v.ninjaLetraOpacidad === 'number' ? Math.min(1, Math.max(0.1, v.ninjaLetraOpacidad)) : 1,
        atajos: {
          completa: v.atajoCompleta ?? atajos.completa,
          recorte: v.atajoRecorte ?? atajos.recorte,
          chat: v.atajoChat ?? atajos.chat,
          nueva: v.atajoNueva ?? atajos.nueva
        }
      };
    } catch {
      return { op: 0.72, fondo: '', letra: '', opLetra: 1, atajos };
    }
  }
  const fondoNinja = $derived(`color-mix(in srgb, ${estilo.fondo || 'var(--sheet, #fff)'} ${Math.round(estilo.op * 100)}%, transparent)`);
  const letraNinja = $derived(`color-mix(in srgb, ${estilo.letra || 'var(--ink, #1c1c1e)'} ${Math.round(estilo.opLetra * 100)}%, transparent)`);
  const ultima = $derived([...estado.mensajes].reverse().find((m) => m.rol === 'asistente' && m.texto)?.texto ?? '');
  const atajo = (a: string) => (a || '').replace(/Space/i, t('Espacio'));

  // tamaño fijo: la conversación se desplaza dentro de la burbuja; mientras llega la
  // respuesta se sigue el final, y al terminar queda a la vista el comienzo de la respuesta
  let antes = false;
  async function desplazar() {
    await tick();
    if (!cuerpo) return;
    if (estado.ocupado) cuerpo.scrollTop = cuerpo.scrollHeight;
    else if (antes) {
      const r = cuerpo.querySelectorAll('.asistente');
      const u = r[r.length - 1] as HTMLElement | undefined;
      cuerpo.scrollTop = u ? u.offsetTop - 4 : cuerpo.scrollHeight;
    }
    antes = estado.ocupado;
  }

  async function enfocar() {
    await tick();
    campo?.focus();
    if (cuerpo && !estado.ocupado) cuerpo.scrollTop = cuerpo.scrollHeight;
  }

  onMount(() => {
    const quitar: (() => void)[] = [];
    void (async () => {
      const e = await invoke<EstadoBurbuja | null>('burbuja_estado');
      if (e && Array.isArray(e.mensajes)) estado = e;
      void desplazar();
      quitar.push(
        await listen<EstadoBurbuja>('burbuja-texto', (e) => {
          const p = e.payload ?? ({} as Partial<EstadoBurbuja>);
          estado = { mensajes: p.mensajes ?? [], ocupado: !!p.ocupado, error: p.error ?? null, ninja: p.ninja };
          estilo = leerEstilo();
          void desplazar();
        })
      );
      quitar.push(await listen('burbuja-enfocar', () => void enfocar()));
    })();
    const tecla = (e: KeyboardEvent) => e.key === 'Escape' && void invoke('burbuja_cerrar');
    window.addEventListener('keydown', tecla);
    const cambio = () => (estilo = leerEstilo());
    window.addEventListener('storage', cambio);
    window.addEventListener('focus', cambio);
    return () => {
      quitar.forEach((q) => q());
      window.removeEventListener('keydown', tecla);
      window.removeEventListener('storage', cambio);
      window.removeEventListener('focus', cambio);
    };
  });

  function enviar() {
    const q = texto.trim();
    if (!q || estado.ocupado) return;
    texto = '';
    // se ve enseguida; la ventana principal manda la conversación completa al responder
    estado = { ...estado, mensajes: [...estado.mensajes, { rol: 'usuario', texto: q }], ocupado: true, error: null };
    void desplazar();
    void invoke('burbuja_preguntar', { texto: q });
  }

  function teclaCampo(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      enviar();
    }
  }

  async function copiar() {
    if (!ultima) return;
    await navigator.clipboard.writeText(ultima);
    copiado = true;
    setTimeout(() => (copiado = false), 1500);
  }
</script>

<div
  class="burbuja"
  class:ninja={estado.ninja}
  style:background={estado.ninja ? fondoNinja : undefined}
  style:color={estado.ninja ? letraNinja : undefined}
  data-tauri-drag-region
>
  <header data-tauri-drag-region>
    <img src="/nativo/explicando-0.webp" alt="" class="robot" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
    <span class="nombre" data-tauri-drag-region>Nativo</span>
    {#if estado.ocupado}<span class="pensando" aria-hidden="true"></span>{/if}
    <span class="sp" data-tauri-drag-region></span>
    {#if ultima}
      <button class="ic" title={copiado ? t('Copiado') : t('Copiar la respuesta')} aria-label={t('Copiar la respuesta')} onclick={copiar}>
        {#if copiado}
          <svg viewBox="0 0 16 16" width="13" height="13"><path d="M3 8.5l3 3 7-7" fill="none" stroke="currentColor" stroke-width="1.6" /></svg>
        {:else}
          <svg viewBox="0 0 16 16" width="13" height="13"><rect x="5" y="5" width="8.5" height="8.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.3" /><path d="M3 10.5V3.5A1 1 0 0 1 4 2.5h6.5" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
        {/if}
      </button>
    {/if}
    <button class="ic" title={`${t('Conversación nueva')} (${atajo(estilo.atajos.nueva)})`} aria-label={t('Conversación nueva')} onclick={() => invoke('burbuja_accion', { que: 'nueva' })}>
      <svg viewBox="0 0 16 16" width="13" height="13"><path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" stroke-width="1.5" /></svg>
    </button>
    <button class="ic" title={t('Abrir en Nativo')} aria-label={t('Abrir en Nativo')} onclick={() => invoke('burbuja_abrir')}>
      <svg viewBox="0 0 16 16" width="13" height="13"><path d="M9 2.5h4.5V7M13.5 2.5L7.5 8.5M12 9.5v3a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.3" /></svg>
    </button>
    <button class="x" title={`${t('Cerrar')} (Esc, ${atajo(estilo.atajos.chat)})`} onclick={() => invoke('burbuja_cerrar')}>×</button>
  </header>
  <div class="cuerpo" bind:this={cuerpo}>
    {#each estado.mensajes as m, i (i)}
      {#if m.rol === 'usuario'}
        <div class="usuario">
          {#if m.captura}<span class="chip">{t('Captura')}</span>{/if}
          {#if m.texto}<span>{m.texto}</span>{/if}
        </div>
      {:else if m.texto}
        <div class="asistente"><Markdown texto={m.texto} /></div>
      {/if}
    {:else}
      {#if !estado.ocupado && !estado.error}
        <p class="muted vacio">
          {t('Escribe una pregunta o toma una captura: {0} la pantalla completa, {1} una parte.', atajo(estilo.atajos.completa), atajo(estilo.atajos.recorte))}
        </p>
      {/if}
    {/each}
    {#if estado.ocupado && !estado.mensajes.at(-1)?.texto}
      <p class="muted">{estado.mensajes.at(-1)?.rol === 'usuario' && estado.mensajes.at(-1)?.captura ? t('Leyendo la captura…') : t('Pensando…')}</p>
    {/if}
    {#if estado.error}<p class="error">{estado.error}</p>{/if}
  </div>
  <div class="entrada">
    <textarea
      bind:this={campo}
      bind:value={texto}
      rows="1"
      placeholder={estado.mensajes.length ? t('Sigue la conversación…') : t('Pregunta algo…')}
      onkeydown={teclaCampo}
    ></textarea>
    <button class="enviar" disabled={!texto.trim() || estado.ocupado} aria-label={t('Enviar')} title={t('Enviar (Enter)')} onclick={enviar}>
      <svg viewBox="0 0 16 16" width="13" height="13"><path d="M8 13V3.5M3.5 8L8 3.5 12.5 8" fill="none" stroke="currentColor" stroke-width="1.6" /></svg>
    </button>
  </div>
</div>

<style>
  :global(html),
  :global(body) {
    background: transparent;
    margin: 0;
    overflow: hidden;
  }
  .burbuja {
    box-sizing: border-box;
    width: 100vw;
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--sheet, #fff);
    color: var(--ink, #1c1c1e);
    border: 1px solid var(--rule, rgba(0, 0, 0, 0.12));
    border-radius: 12px;
    font-size: 13px;
    line-height: 1.45;
  }
  /* modo ninja: más pequeña y transparente, con los colores de Ajustes */
  .burbuja.ninja {
    border-color: color-mix(in srgb, var(--rule, #000) 40%, transparent);
    font-size: 12px;
  }
  .burbuja.ninja header,
  .burbuja.ninja .entrada {
    border-color: transparent;
  }
  .burbuja.ninja .robot {
    display: none;
  }
  .burbuja.ninja :global(*) {
    color: inherit;
  }
  .burbuja.ninja .usuario,
  .burbuja.ninja textarea {
    background: color-mix(in srgb, currentColor 8%, transparent);
  }
  header {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px 5px 10px;
    border-bottom: 1px solid var(--rule-soft, rgba(0, 0, 0, 0.08));
    cursor: move;
  }
  .robot {
    width: 20px;
    height: 20px;
  }
  .nombre {
    font-weight: 600;
  }
  .sp {
    flex: 1;
    align-self: stretch;
  }
  .pensando {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    border: 2px solid var(--solver, #0a84ff);
    border-top-color: transparent;
    animation: girar 0.8s linear infinite;
  }
  @keyframes girar {
    to {
      transform: rotate(360deg);
    }
  }
  .ic,
  .x {
    border: 0;
    background: transparent;
    color: inherit;
    opacity: 0.55;
    cursor: pointer;
    padding: 2px 3px;
    display: grid;
    place-items: center;
    border-radius: 5px;
  }
  .x {
    font-size: 18px;
    line-height: 1;
  }
  .ic:hover,
  .x:hover {
    opacity: 1;
  }
  .cuerpo {
    padding: 6px 10px;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
    scrollbar-width: thin;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .usuario {
    align-self: flex-end;
    max-width: 85%;
    background: var(--fill, rgba(0, 0, 0, 0.05));
    border-radius: 10px;
    padding: 3px 9px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    white-space: pre-wrap;
  }
  .chip {
    font-size: 11px;
    opacity: 0.7;
  }
  .asistente :global(p:first-child) {
    margin-top: 0;
  }
  .asistente :global(p:last-child) {
    margin-bottom: 0;
  }
  .muted {
    opacity: 0.65;
    margin: 0;
  }
  .vacio {
    margin: auto 0;
    text-align: center;
    font-size: 12px;
  }
  .error {
    color: var(--bad, #c62828);
    margin: 0;
  }
  .entrada {
    display: flex;
    gap: 6px;
    align-items: flex-end;
    padding: 6px 8px 8px;
    border-top: 1px solid var(--rule-soft, rgba(0, 0, 0, 0.08));
  }
  textarea {
    flex: 1;
    resize: none;
    font: inherit;
    color: inherit;
    border: 0;
    outline: none;
    background: var(--fill, rgba(0, 0, 0, 0.05));
    border-radius: 8px;
    padding: 5px 8px;
    max-height: 64px;
    field-sizing: content;
  }
  textarea::placeholder {
    color: inherit;
    opacity: 0.5;
  }
  .enviar {
    border: 0;
    border-radius: 50%;
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    background: var(--solver, #0a84ff);
    color: #fff;
    cursor: pointer;
    flex: none;
  }
  .burbuja.ninja .enviar {
    background: color-mix(in srgb, currentColor 18%, transparent);
  }
  .enviar:disabled {
    opacity: 0.35;
    cursor: default;
  }
</style>
