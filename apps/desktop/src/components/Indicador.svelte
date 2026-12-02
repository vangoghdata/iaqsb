<script lang="ts">
  // Modo ninja: la marca diminuta de la esquina inferior derecha. Rayita horizontal
  // mientras el asistente piensa (o todavía no hay respuesta); vertical cuando respondió,
  // y así se queda hasta que vuelva a pensar. No se toca (deja pasar los clics): la
  // burbuja se abre con el atajo del chat (por defecto Alt+Shift+Espacio).
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import type { EstadoBurbuja } from '../lib/burbuja.svelte';

  let estado = $state<Partial<EstadoBurbuja>>({});
  const lista = $derived.by(() => {
    if (estado.ocupado) return false;
    const u = estado.mensajes?.at(-1);
    return !!estado.error || (u?.rol === 'asistente' && !!u.texto);
  });

  onMount(() => {
    let quitar: (() => void) | undefined;
    void (async () => {
      estado = (await invoke<Partial<EstadoBurbuja> | null>('burbuja_estado')) ?? {};
      quitar = await listen<Partial<EstadoBurbuja>>('burbuja-texto', (e) => (estado = e.payload));
    })();
    return () => quitar?.();
  });
</script>

<div class="marca" class:lista aria-hidden="true"><span></span></div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
    margin: 0;
    overflow: hidden;
  }
  /* la marca ocupa 16 × 16 en la esquina inferior izquierda de la ventana */
  .marca {
    position: fixed;
    left: 0;
    bottom: 0;
    width: 16px;
    height: 16px;
    display: grid;
    place-items: center;
    pointer-events: none;
  }
  span {
    display: block;
    width: 9px;
    height: 2px;
    border-radius: 1px;
    background: rgba(140, 140, 140, 0.75);
    transition: all 0.25s ease;
  }
  .lista span {
    width: 2px;
    height: 9px;
  }
</style>
