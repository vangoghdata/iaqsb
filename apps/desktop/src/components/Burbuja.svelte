<script lang="ts">
  // La burbuja del modo burbuja: una ventana pequeña junto al reloj con la respuesta
  // del asistente a la captura. No hace ruido ni abre la ventana principal.
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Markdown from './chat/Markdown.svelte';
  import { t } from '../lib/i18n.svelte';

  type Estado = { fase: 'pensando' | 'listo' | 'error'; texto: string; listo: boolean; ninja?: boolean };
  let estado = $state<Estado>({ fase: 'pensando', texto: '', listo: false });
  let caja: HTMLElement | undefined = $state();
  let copiado = $state(false);

  // colores y transparencia del modo ninja (Ajustes → Modo burbuja), leídos de los ajustes guardados
  type Estilo = { op: number; fondo: string; letra: string };
  let estilo = $state<Estilo>(leerEstilo());
  function leerEstilo(): Estilo {
    try {
      const v = JSON.parse(localStorage.getItem('iaqsb.ajustes') ?? '{}') ?? {};
      return { op: typeof v.ninjaOpacidad === 'number' ? Math.min(0.95, Math.max(0, v.ninjaOpacidad)) : 0.72, fondo: v.ninjaFondo || '', letra: v.ninjaLetra || '' };
    } catch {
      return { op: 0.72, fondo: '', letra: '' };
    }
  }
  const fondoNinja = $derived(`color-mix(in srgb, ${estilo.fondo || 'var(--sheet, #fff)'} ${Math.round(estilo.op * 100)}%, transparent)`);

  // tamaño fijo: la respuesta larga se desplaza dentro de la burbuja (no la agranda)
  let cuerpo: HTMLElement | undefined = $state();
  async function ajustarAlto() {
    await tick();
    if (cuerpo && !estado.listo) cuerpo.scrollTop = cuerpo.scrollHeight;
    else if (cuerpo && estado.listo) cuerpo.scrollTop = 0;
  }

  onMount(() => {
    let quitar: (() => void) | undefined;
    void (async () => {
      estado = (await invoke<Estado>('burbuja_estado')) ?? estado;
      void ajustarAlto();
      quitar = await listen<Estado>('burbuja-texto', (e) => {
        estado = e.payload;
        estilo = leerEstilo();
        void ajustarAlto();
      });
    })();
    const tecla = (e: KeyboardEvent) => e.key === 'Escape' && void invoke('burbuja_cerrar');
    window.addEventListener('keydown', tecla);
    const cambio = () => (estilo = leerEstilo());
    window.addEventListener('storage', cambio);
    window.addEventListener('focus', cambio);
    return () => {
      quitar?.();
      window.removeEventListener('keydown', tecla);
      window.removeEventListener('storage', cambio);
      window.removeEventListener('focus', cambio);
    };
  });

  async function copiar() {
    await navigator.clipboard.writeText(estado.texto);
    copiado = true;
    setTimeout(() => (copiado = false), 1500);
  }
</script>

<div
  class="burbuja"
  class:ninja={estado.ninja}
  style:background={estado.ninja ? fondoNinja : undefined}
  style:color={estado.ninja && estilo.letra ? estilo.letra : undefined}
  bind:this={caja}
  data-tauri-drag-region
>
  <header data-tauri-drag-region>
    <img src="/nativo/explicando-0.webp" alt="" class="robot" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
    <span class="nombre" data-tauri-drag-region>Nativo</span>
    {#if !estado.listo}<span class="pensando" aria-hidden="true"></span>{/if}
    <span class="sp" data-tauri-drag-region></span>
    <button class="x" title={t('Cerrar (Esc)')} onclick={() => invoke('burbuja_cerrar')}>×</button>
  </header>
  <div class="cuerpo" bind:this={cuerpo}>
    {#if estado.fase === 'error'}
      <p class="error">{estado.texto}</p>
    {:else if estado.texto}
      <Markdown texto={estado.texto} />
    {:else}
      <p class="muted">{t('Leyendo la captura…')}</p>
    {/if}
  </div>
  {#if estado.listo && estado.fase !== 'error'}
    <footer>
      <button onclick={copiar}>{copiado ? t('Copiado') : t('Copiar')}</button>
      <button onclick={() => invoke('burbuja_abrir')}>{t('Abrir en Nativo')}</button>
      <button onclick={() => invoke('burbuja_capturar')}>{t('Otra captura')}</button>
    </footer>
  {/if}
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
  /* modo ninja: más pequeña y transparente */
  .burbuja.ninja {
    border-color: color-mix(in srgb, var(--rule, #000) 40%, transparent);
    font-size: 12px;
  }
  .burbuja.ninja header,
  .burbuja.ninja footer {
    border-color: transparent;
  }
  .burbuja.ninja .robot {
    display: none;
  }
  /* la letra elegida también en la respuesta y los botones */
  .burbuja.ninja :global(*) {
    color: inherit;
  }
  .burbuja.ninja footer button {
    border-color: color-mix(in srgb, currentColor 30%, transparent);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px 6px;
    border-bottom: 1px solid var(--rule-soft, rgba(0, 0, 0, 0.08));
    cursor: move;
  }
  .robot {
    width: 22px;
    height: 22px;
  }
  .nombre {
    font-weight: 600;
  }
  .sp {
    flex: 1;
    align-self: stretch;
  }
  .pensando {
    width: 10px;
    height: 10px;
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
  .x {
    border: 0;
    background: transparent;
    font-size: 18px;
    line-height: 1;
    color: inherit;
    opacity: 0.6;
    cursor: pointer;
  }
  .x:hover {
    opacity: 1;
  }
  .cuerpo {
    padding: 8px 12px;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
    scrollbar-width: thin;
  }
  .muted {
    opacity: 0.65;
    margin: 0;
  }
  .error {
    color: var(--bad, #c62828);
    margin: 0;
  }
  footer {
    display: flex;
    gap: 6px;
    padding: 6px 10px 8px;
    border-top: 1px solid var(--rule-soft, rgba(0, 0, 0, 0.08));
  }
  footer button {
    font: inherit;
    font-size: 12px;
    padding: 3px 9px;
    border-radius: 6px;
    border: 1px solid var(--rule, rgba(0, 0, 0, 0.15));
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
</style>
