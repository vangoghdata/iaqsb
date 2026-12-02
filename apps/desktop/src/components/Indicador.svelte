<script lang="ts">
  // Modo ninja: la marca diminuta de la esquina inferior derecha. Rayita horizontal
  // mientras no hay respuesta nueva; vertical cuando el asistente terminó. Al tocarla
  // sale la burbuja con la respuesta.
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';

  type Estado = { fase?: string; listo?: boolean; visto?: boolean };
  let estado = $state<Estado>({});
  const lista = $derived(!!estado.listo && !estado.visto);

  onMount(() => {
    let quitar: (() => void) | undefined;
    void (async () => {
      estado = (await invoke<Estado>('burbuja_estado')) ?? {};
      quitar = await listen<Estado>('burbuja-texto', (e) => (estado = e.payload));
    })();
    return () => quitar?.();
  });
</script>

<button class="marca" class:lista aria-label="Nativo" onclick={() => invoke('burbuja_mostrar')}><span></span></button>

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
    border: 0;
    padding: 0;
    background: transparent;
    display: grid;
    place-items: center;
    cursor: pointer;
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
