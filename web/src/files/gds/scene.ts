// The frame's shapes on the graphics card. Placements of a cell are instances of one geometry,
// so panning and zooming only change two numbers.

import { triangulate, type Frame, type FrameGroup } from "./frame";

export interface Look {
  index: number;
  fill: [number, number, number];
  frame: [number, number, number];
  pattern: Uint32Array;
}

// The rectangles of large cells: the card makes the corners, so the array that arrived is
// all there is to upload.
const RECTS = `#version 300 es
in vec4 rect;
uniform vec2 offset;
uniform vec2 scale;
void main() {
  bool right = gl_VertexID == 1 || gl_VertexID == 2;
  vec2 world = vec2(right ? rect.z : rect.x, gl_VertexID >= 2 ? rect.w : rect.y);
  gl_Position = vec4((world + offset) * scale, 0.0, 1.0);
}`;

const VERTEX = `#version 300 es
in vec2 at;
in vec4 turn;
in vec2 move;
uniform vec2 offset;
uniform vec2 scale;
void main() {
  vec2 world = mat2(turn.xy, turn.zw) * at + move;
  gl_Position = vec4((world + offset) * scale, 0.0, 1.0);
}`;

// The pattern is fixed to the screen, so shapes of one layer that overlap read as one.
const FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform uint pattern[32];
uniform bool solid;
uniform vec3 colour;
uniform int cell;
out vec4 out_colour;
void main() {
  ivec2 p = (ivec2(gl_FragCoord.xy) / cell) & 31;
  if (!solid && ((pattern[p.y] >> uint(p.x)) & 1u) == 0u) discard;
  out_colour = vec4(colour, 1.0);
}`;

interface Part {
  layer: number;
  fill: WebGLVertexArrayObject;
  fills: number;
  line: WebGLVertexArrayObject;
  lines: number;
  instances: number;
}

interface Rects {
  layer: number;
  array: WebGLVertexArrayObject;
  count: number;
  /** Boxes standing for tiny cells have none: at their size those would be solid colour. */
  edges: boolean;
}

interface Program {
  program: WebGLProgram;
  offset: WebGLUniformLocation | null;
  scale: WebGLUniformLocation | null;
  pattern: WebGLUniformLocation | null;
  solid: WebGLUniformLocation | null;
  colour: WebGLUniformLocation | null;
  cell: WebGLUniformLocation | null;
}

/** Triangles and edges of a layer's rectangles and polygons. */
function vertices(rects: Float32Array, counts: Float32Array, points: Float32Array) {
  const fill: number[] = [];
  const line: number[] = [];
  for (let i = 0; i < rects.length; i += 4) {
    const [x0, y0, x1, y1] = [rects[i], rects[i + 1], rects[i + 2], rects[i + 3]];
    fill.push(x0, y0, x1, y0, x1, y1, x0, y0, x1, y1, x0, y1);
    line.push(x0, y0, x1, y0, x1, y0, x1, y1, x1, y1, x0, y1, x0, y1, x0, y0);
  }
  let from = 0;
  for (const count of counts) {
    const own = points.subarray(from, from + count * 2);
    from += count * 2;
    for (const i of triangulate(own)) fill.push(own[2 * i], own[2 * i + 1]);
    for (let i = 0; i < count; i++) {
      const j = (i + 1) % count;
      line.push(own[2 * i], own[2 * i + 1], own[2 * j], own[2 * j + 1]);
    }
  }
  return { fill: new Float32Array(fill), line: new Float32Array(line) };
}

function program(gl: WebGL2RenderingContext, vertex: string, names: string[]): Program {
  const made = gl.createProgram();
  for (const [kind, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, FRAGMENT],
  ] as const) {
    const shader = gl.createShader(kind)!;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(made, shader);
  }
  names.forEach((name, i) => gl.bindAttribLocation(made, i, name));
  gl.linkProgram(made);
  const u = (name: string) => gl.getUniformLocation(made, name);
  return {
    program: made,
    offset: u("offset"),
    scale: u("scale"),
    pattern: u("pattern"),
    solid: u("solid"),
    colour: u("colour"),
    cell: u("cell"),
  };
}

export class Scene {
  private gl: WebGL2RenderingContext;
  private shapes: Program;
  private boxes: Program;
  private parts = new Map<number, Part[]>();
  private rects = new Map<number, Rects[]>();
  private made: (WebGLBuffer | WebGLVertexArrayObject)[] = [];
  private fence: WebGLSync | null = null;
  origin: [number, number] = [0, 0];

  static create(canvas: HTMLCanvasElement): Scene | null {
    const gl = canvas.getContext("webgl2", { antialias: false, depth: false, alpha: false });
    return gl && new Scene(gl);
  }

  private constructor(gl: WebGL2RenderingContext) {
    this.gl = gl;
    this.shapes = program(gl, VERTEX, ["at", "turn", "move"]);
    this.boxes = program(gl, RECTS, ["rect"]);
  }

  private buffer(data: Float32Array) {
    const buffer = this.gl.createBuffer();
    this.made.push(buffer);
    this.gl.bindBuffer(this.gl.ARRAY_BUFFER, buffer);
    this.gl.bufferData(this.gl.ARRAY_BUFFER, data, this.gl.STATIC_DRAW);
    return buffer;
  }

  private vertexArray() {
    const array = this.gl.createVertexArray();
    this.made.push(array);
    this.gl.bindVertexArray(array);
    return array;
  }

  private array(shape: Float32Array, instances: WebGLBuffer) {
    const gl = this.gl;
    const array = this.vertexArray();
    this.buffer(shape);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.bindBuffer(gl.ARRAY_BUFFER, instances);
    for (const [at, size, from] of [
      [1, 4, 0],
      [2, 2, 16],
    ]) {
      gl.enableVertexAttribArray(at);
      gl.vertexAttribPointer(at, size, gl.FLOAT, false, 24, from);
      gl.vertexAttribDivisor(at, 1);
    }
    gl.bindVertexArray(null);
    return array;
  }

  private rectArray(rects: Float32Array) {
    const gl = this.gl;
    const array = this.vertexArray();
    this.buffer(rects);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0);
    gl.vertexAttribDivisor(0, 1);
    gl.bindVertexArray(null);
    return array;
  }

  private free() {
    for (const thing of this.made) {
      if (thing instanceof WebGLBuffer) this.gl.deleteBuffer(thing);
      else this.gl.deleteVertexArray(thing);
    }
    this.made = [];
    this.parts.clear();
    this.rects.clear();
  }

  load(frame: Frame) {
    this.free();
    this.origin = frame.origin;
    for (const group of frame.groups) this.add(group);
  }

  private add(group: FrameGroup) {
    const instances = this.buffer(group.instances);
    const none = new Float32Array();
    for (const layer of group.layers) {
      let { rects } = layer;
      if (group.cell === null && rects.length) {
        push(this.rects, layer.layer, {
          layer: layer.layer,
          array: this.rectArray(rects),
          count: rects.length / 4,
          edges: !group.boxed,
        });
        rects = none;
      }
      if (!rects.length && !layer.counts.length) continue;
      const { fill, line } = vertices(rects, layer.counts, layer.points);
      push(this.parts, layer.layer, {
        layer: layer.layer,
        fill: this.array(fill, instances),
        fills: fill.length / 2,
        line: this.array(line, instances),
        lines: line.length / 2,
        instances: group.instances.length / 6,
      });
    }
  }

  /** Whether the card is still busy with the last picture. */
  busy(): boolean {
    const gl = this.gl;
    if (!this.fence) return false;
    if (gl.getSyncParameter(this.fence, gl.SYNC_STATUS) !== gl.SIGNALED) return !gl.isContextLost();
    gl.deleteSync(this.fence);
    this.fence = null;
    return false;
  }

  /** Draws the layers in the order given. `offset` is the frame's origin from the centre of the
   *  window, in database units; `ratio` is device pixels to a CSS pixel. */
  draw(looks: Look[], offset: [number, number], s: number, ratio: number, background: [number, number, number]) {
    const gl = this.gl;
    const { width, height } = gl.canvas;
    gl.viewport(0, 0, width, height);
    gl.clearColor(...background, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    for (const p of [this.shapes, this.boxes]) {
      gl.useProgram(p.program);
      gl.uniform2f(p.offset, ...offset);
      gl.uniform2f(p.scale, (2 * s * ratio) / width, (2 * s * ratio) / height);
      // One pattern dot to a CSS pixel.
      gl.uniform1i(p.cell, Math.max(1, Math.round(ratio)));
    }
    const colour = (p: Program, look: Look, solid: boolean) => {
      gl.useProgram(p.program);
      gl.uniform1uiv(p.pattern, look.pattern);
      gl.uniform1i(p.solid, solid ? 1 : 0);
      gl.uniform3f(p.colour, ...(solid ? look.frame : look.fill));
    };
    for (const look of looks) {
      const parts = this.parts.get(look.index) ?? [];
      const rects = this.rects.get(look.index) ?? [];
      for (const solid of [false, true]) {
        if (parts.length) colour(this.shapes, look, solid);
        for (const part of parts) {
          const array = solid ? part.line : part.fill;
          gl.bindVertexArray(array);
          gl.drawArraysInstanced(solid ? gl.LINES : gl.TRIANGLES, 0, solid ? part.lines : part.fills, part.instances);
        }
        if (rects.length) colour(this.boxes, look, solid);
        for (const { array, count, edges } of rects) {
          if (solid && !edges) continue;
          gl.bindVertexArray(array);
          gl.drawArraysInstanced(solid ? gl.LINE_LOOP : gl.TRIANGLE_FAN, 0, 4, count);
        }
      }
    }
    gl.bindVertexArray(null);
    if (this.fence) gl.deleteSync(this.fence);
    this.fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    gl.flush();
  }

  dispose() {
    this.free();
    this.gl.deleteProgram(this.shapes.program);
    this.gl.deleteProgram(this.boxes.program);
    // A browser keeps only so many contexts and drops the oldest, which may be a terminal's.
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
}

function push<T>(map: Map<number, T[]>, key: number, value: T) {
  const list = map.get(key);
  if (list) list.push(value);
  else map.set(key, [value]);
}
