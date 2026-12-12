const VERTEX = `#version 300 es
void main() {
    vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;

uniform vec2 uRes;
uniform float uTime;
uniform vec3 uC0;
uniform vec3 uC1;
uniform vec3 uC2;
uniform vec3 uC3;

out vec4 fragColor;

void main() {
    vec2 p = (gl_FragCoord.xy - 0.5 * uRes) / uRes.y;
    float t = uTime * 0.07;

    vec2 warp = vec2(sin(p.y * 2.2 + t * 1.7), cos(p.x * 1.9 - t * 1.3)) * 0.16;
    vec2 q = p + warp;

    vec2 b0 = vec2(sin(t * 1.2) * 0.50, cos(t * 0.9) * 0.28);
    vec2 b1 = vec2(cos(t * 0.7 + 2.1) * 0.62, sin(t * 0.8 + 1.2) * 0.34);
    vec2 b2 = vec2(sin(t * 0.6 + 4.0) * 0.42, cos(t * 1.1 + 0.4) * 0.42);
    vec2 b3 = vec2(cos(t * 0.9 + 1.3) * 0.55, sin(t * 0.7 + 3.1) * 0.22);

    float w0 = exp(-dot(q - b0, q - b0) * 3.2);
    float w1 = exp(-dot(q - b1, q - b1) * 4.8);
    float w2 = exp(-dot(q - b2, q - b2) * 5.6);
    float w3 = exp(-dot(q - b3, q - b3) * 7.4);

    vec3 col = uC0 * w0 * 0.95 + uC1 * w1 * 0.72 + uC2 * w2 * 0.85 + uC3 * w3 * 0.55;
    col += vec3(0.010, 0.010, 0.014);

    float vignette = smoothstep(1.3, 0.12, length(p));
    col *= mix(0.38, 1.0, vignette);
    col = col / (col + vec3(0.82));

    float dither = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    col += dither / 255.0;

    fragColor = vec4(col, 1.0);
}`;

function compile(gl, type, source) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
        console.warn('Aurora shader:', gl.getShaderInfoLog(shader));
        gl.deleteShader(shader);
        return null;
    }
    return shader;
}

export function createAurora(canvas, initialColors) {
    if (!canvas) return null;

    const gl = canvas.getContext('webgl2', {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        powerPreference: 'low-power',
    });
    if (!gl) return null;

    const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX);
    const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT);
    if (!vertex || !fragment) return null;

    const program = gl.createProgram();
    gl.attachShader(program, vertex);
    gl.attachShader(program, fragment);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
        console.warn('Aurora link:', gl.getProgramInfoLog(program));
        return null;
    }

    gl.useProgram(program);
    gl.bindVertexArray(gl.createVertexArray());

    const uRes = gl.getUniformLocation(program, 'uRes');
    const uTime = gl.getUniformLocation(program, 'uTime');
    const uColors = [
        gl.getUniformLocation(program, 'uC0'),
        gl.getUniformLocation(program, 'uC1'),
        gl.getUniformLocation(program, 'uC2'),
        gl.getUniformLocation(program, 'uC3'),
    ];

    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const dpr = () => Math.min(window.devicePixelRatio || 1, 1.5);

    let current = initialColors.map((color) => [...color]);
    let target = initialColors.map((color) => [...color]);
    let raf = 0;
    let running = false;
    let visible = true;
    let last = performance.now();
    let elapsed = 0;

    function resize() {
        const rect = canvas.getBoundingClientRect();
        const width = Math.max(1, Math.round(rect.width * dpr()));
        const height = Math.max(1, Math.round(rect.height * dpr()));
        if (canvas.width !== width || canvas.height !== height) {
            canvas.width = width;
            canvas.height = height;
            gl.viewport(0, 0, width, height);
        }
        gl.uniform2f(uRes, width, height);
        render(0);
    }

    function render(dt) {
        const smoothing = reduced ? 1 : 1 - Math.exp(-Math.min(dt, 0.05) * 3.2);
        for (let i = 0; i < current.length; i += 1) {
            for (let c = 0; c < 3; c += 1) {
                current[i][c] += (target[i][c] - current[i][c]) * smoothing;
            }
            gl.uniform3fv(uColors[i], current[i]);
        }
        gl.uniform1f(uTime, elapsed);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
    }

    function loop(now) {
        const dt = (now - last) / 1000;
        last = now;
        elapsed += dt;
        render(dt);
        if (running) raf = requestAnimationFrame(loop);
    }

    function start() {
        if (reduced || running || !visible || document.hidden) return;
        running = true;
        last = performance.now();
        raf = requestAnimationFrame(loop);
    }

    function stop() {
        running = false;
        cancelAnimationFrame(raf);
    }

    function setColors(colors) {
        target = colors.map((color) => [...color]);
        if (reduced) {
            current = colors.map((color) => [...color]);
            render(0);
        }
    }

    const resizeObserver = new ResizeObserver(resize);
    resizeObserver.observe(canvas);
    resize();
    start();

    if (!reduced) {
        const intersection = new IntersectionObserver(
            ([entry]) => {
                visible = entry.isIntersecting;
                if (visible) start();
                else stop();
            },
            { threshold: 0 },
        );
        intersection.observe(canvas);

        document.addEventListener('visibilitychange', () => {
            if (document.hidden) stop();
            else start();
        });

        return {
            setColors,
            destroy() {
                stop();
                resizeObserver.disconnect();
                intersection.disconnect();
            },
        };
    }

    return {
        setColors,
        destroy() {
            stop();
            resizeObserver.disconnect();
        },
    };
}
