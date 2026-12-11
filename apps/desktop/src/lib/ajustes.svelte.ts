// Ajustes de la aplicación (se guardan en este equipo). La página de Ajustes
// (components/ajustes/AjustesPage.svelte) los edita; el resto de la app los lee.

import { esAgente, proveedor, type Conexion } from './proveedores';
import { inTauri } from './backend';
import { t } from './i18n.svelte';

const CLAVE = 'iaqsb.ajustes';

/** Versión de IAQSB (la del instalador). */
export const VERSION = '0.2.0';

export type Nivel = 'pregrado' | 'posgrado';
export type Separador = 'auto' | 'punto' | 'coma';

/** Cuánto razona el modelo antes de responder: más alto, mejor en problemas difíciles, pero más lento y costoso. */
export type Razonamiento = 'auto' | 'low' | 'medium' | 'high' | 'xhigh' | 'max';

interface Datos {
  nivel: Nivel;
  decimales: number;
  separador: Separador;
  autoguardado: boolean;
  /** Proveedor del asistente de IA (ver proveedores.ts). */
  proveedor: string;
  /** Clave de la API de cada proveedor (solo en este equipo). */
  claves: Record<string, string>;
  /** Modelo elegido en cada proveedor. */
  modelos: Record<string, string>;
  /** Dirección propia de cada proveedor (si se cambió). */
  urls: Record<string, string>;
  /** Nivel de razonamiento del asistente (auto = el que trae el modelo). */
  razonamiento: Razonamiento;
  /** Al resolver, mostrar el paso a paso cuando el método lo tiene. */
  pasos: boolean;
  /** Animaciones de Nativo (el robot del asistente). */
  nativo: boolean;
  /** Opciones del Solver de Excel (para las materias que se trabajan en Excel). */
  excel: boolean;
  /** Modo burbuja: Nativo queda en la bandeja y responde capturas en una burbuja. */
  burbuja: boolean;
  /** Atajos globales del modo burbuja ('' = sin atajo): captura completa, captura recortada, abrir o cerrar el chat y conversación nueva. */
  atajoCompleta: string;
  atajoRecorte: string;
  atajoChat: string;
  atajoNueva: string;
  /** Lo que se le pide al asistente con cada captura (vacío = lo de siempre). */
  burbujaPrompt: string;
  /** Modo ninja: una marca diminuta en la esquina en vez de abrir la burbuja. */
  burbujaNinja: boolean;
  /** Burbuja del modo ninja: opacidad del fondo (0 a 0.95, es decir, transparencia del 5 al 100 %), color del fondo y de la letra ('' = los del tema). */
  ninjaOpacidad: number;
  ninjaFondo: string;
  ninjaLetra: string;
  /** Opacidad de la letra de la burbuja del modo ninja (0.1 a 1). */
  ninjaLetraOpacidad: number;
  /** Carpeta del curso: material que el asistente conoce (diapositivas, PDF, Excel, notas). '' = ninguna. */
  conocimientoCarpeta: string;
  /** Carpetas de cursos que se han usado (para cambiar de una a otra). */
  conocimientoCarpetas: string[];
  /** Ventana de contexto del modelo (tokens): de ella salen cuánto material entra completo y cuándo se compacta. */
  contextoVentana: number;
  /** Compactar la conversación (resumir lo antiguo) cuando se acerca al límite del contexto. */
  autocompactar: boolean;
  /** Autor, curso e institución para la portada de los informes. */
  autor: string;
  curso: string;
  institucion: string;
}

const DEF: Datos = {
  nivel: 'pregrado',
  decimales: 4,
  separador: 'auto',
  autoguardado: true,
  proveedor: 'openrouter',
  claves: {},
  modelos: {},
  urls: {},
  razonamiento: 'auto',
  pasos: true,
  nativo: true,
  excel: true,
  burbuja: false,
  atajoCompleta: 'Alt+Shift+Q',
  atajoRecorte: 'Alt+Shift+W',
  atajoChat: 'Alt+Shift+Space',
  atajoNueva: 'Alt+Shift+R',
  burbujaPrompt: '',
  burbujaNinja: false,
  ninjaOpacidad: 0.72,
  ninjaFondo: '',
  ninjaLetra: '',
  ninjaLetraOpacidad: 1,
  conocimientoCarpeta: '',
  conocimientoCarpetas: [],
  contextoVentana: 200000,
  autocompactar: true,
  autor: '',
  curso: '',
  institucion: ''
};

function leer(): Datos {
  try {
    const v = JSON.parse(localStorage.getItem(CLAVE) ?? '{}') ?? {};
    const d: Datos = { ...DEF, ...v, claves: { ...(v.claves ?? {}) }, modelos: { ...(v.modelos ?? {}) }, urls: { ...(v.urls ?? {}) } };
    // ajustes de la versión anterior (solo Claude)
    if (typeof v.claveClaude === 'string' && v.claveClaude.trim() && !d.claves.anthropic) {
      d.claves.anthropic = v.claveClaude.trim();
      if (!v.proveedor) d.proveedor = 'anthropic';
    }
    if (typeof v.modeloClaude === 'string' && v.modeloClaude && !d.modelos.anthropic) d.modelos.anthropic = v.modeloClaude;
    return d;
  } catch {
    return { ...DEF, claves: {}, modelos: {}, urls: {} };
  }
}

class Ajustes {
  private d = leer();
  nivel = $state<Nivel>(this.d.nivel);
  decimales = $state(this.d.decimales);
  separador = $state<Separador>(this.d.separador);
  autoguardado = $state(this.d.autoguardado);
  proveedor = $state(this.d.proveedor);
  claves = $state<Record<string, string>>(this.d.claves);
  modelos = $state<Record<string, string>>(this.d.modelos);
  urls = $state<Record<string, string>>(this.d.urls);
  razonamiento = $state<Razonamiento>(this.d.razonamiento);
  pasos = $state(this.d.pasos);
  nativo = $state(this.d.nativo);
  excel = $state(this.d.excel ?? true);
  burbuja = $state(this.d.burbuja ?? false);
  atajoCompleta = $state(this.d.atajoCompleta ?? DEF.atajoCompleta);
  atajoRecorte = $state(this.d.atajoRecorte ?? DEF.atajoRecorte);
  atajoChat = $state(this.d.atajoChat ?? DEF.atajoChat);
  atajoNueva = $state(this.d.atajoNueva ?? DEF.atajoNueva);
  burbujaPrompt = $state(this.d.burbujaPrompt ?? '');
  burbujaNinja = $state(this.d.burbujaNinja ?? false);
  ninjaOpacidad = $state(this.d.ninjaOpacidad ?? 0.72);
  ninjaFondo = $state(this.d.ninjaFondo ?? '');
  ninjaLetra = $state(this.d.ninjaLetra ?? '');
  ninjaLetraOpacidad = $state(this.d.ninjaLetraOpacidad ?? 1);
  conocimientoCarpeta = $state(this.d.conocimientoCarpeta ?? '');
  conocimientoCarpetas = $state<string[]>(
    Array.isArray(this.d.conocimientoCarpetas)
      ? this.d.conocimientoCarpetas
      : this.d.conocimientoCarpeta
        ? [this.d.conocimientoCarpeta]
        : []
  );
  contextoVentana = $state(this.d.contextoVentana ?? 200000);
  autocompactar = $state(this.d.autocompactar ?? true);
  autor = $state(this.d.autor);
  curso = $state(this.d.curso);
  institucion = $state(this.d.institucion);
  /** Página de Ajustes abierta. */
  abierta = $state(false);
  /** Sección de la página que se muestra. */
  seccion = $state<string>('general');

  guardar() {
    const d: Datos = {
      nivel: this.nivel,
      decimales: this.decimales,
      separador: this.separador,
      autoguardado: this.autoguardado,
      proveedor: this.proveedor,
      claves: $state.snapshot(this.claves),
      modelos: $state.snapshot(this.modelos),
      urls: $state.snapshot(this.urls),
      razonamiento: this.razonamiento,
      pasos: this.pasos,
      nativo: this.nativo,
      excel: this.excel,
      burbuja: this.burbuja,
      atajoCompleta: this.atajoCompleta,
      atajoRecorte: this.atajoRecorte,
      atajoChat: this.atajoChat,
      atajoNueva: this.atajoNueva,
      burbujaPrompt: this.burbujaPrompt,
      burbujaNinja: this.burbujaNinja,
      ninjaOpacidad: this.ninjaOpacidad,
      ninjaFondo: this.ninjaFondo,
      ninjaLetra: this.ninjaLetra,
      ninjaLetraOpacidad: this.ninjaLetraOpacidad,
      conocimientoCarpeta: this.conocimientoCarpeta,
      conocimientoCarpetas: $state.snapshot(this.conocimientoCarpetas),
      contextoVentana: this.contextoVentana,
      autocompactar: this.autocompactar,
      autor: this.autor,
      curso: this.curso,
      institucion: this.institucion
    };
    try {
      localStorage.setItem(CLAVE, JSON.stringify(d));
    } catch {
      /* sin almacenamiento: vale para esta sesión */
    }
  }

  /** Proveedor, dirección, clave y modelo del asistente de IA. */
  get conexion(): Conexion {
    const p = proveedor(this.proveedor);
    return {
      p,
      url: this.urls[p.id]?.trim() || p.url,
      clave: this.claves[p.id] ?? '',
      modelo: (this.modelos[p.id] ?? p.modelo).trim()
    };
  }

  /** ¿El asistente tiene lo necesario para conversar (dirección, clave si hace falta y modelo)? */
  get iaLista(): boolean {
    const c = this.conexion;
    // con la suscripción basta con la app de escritorio (el programa se revisa al conversar)
    if (esAgente(c.p.tipo)) return inTauri;
    return !!c.url.trim() && !!c.modelo && (c.p.clave !== 'si' || !!c.clave.trim());
  }

  /** «OpenRouter · qwen/qwen3…» */
  get iaNombre(): string {
    const c = this.conexion;
    const n = t(c.p.nombre);
    return c.modelo ? `${n} · ${c.modelo}` : n;
  }

  abrir(seccion = 'general') {
    this.seccion = seccion;
    this.abierta = true;
  }

}

export const ajustes = new Ajustes();
