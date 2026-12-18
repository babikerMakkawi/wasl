// Thousands of dots that form one shape, flow with the speed of the downloads
// and make way for the mouse. One small square per dot.

struct Scene {
    // time, morph 0..1, shape before, shape now
    a: vec4f,
    // energy, problem 0..1, share of the file that is here, pixels per point
    b: vec4f,
    // brightness, size, mouse strength, time of the last click
    c: vec4f,
    // width, height, grid columns, grid rows
    size: vec4f,
    // mouse, centre (all -1..1)
    at: vec4f,
    // click, light theme 0/1, unused
    click: vec4f,
    main: vec4f,
    second: vec4f,
    problem: vec4f,
}
@group(0) @binding(0) var<uniform> u: Scene;

struct Out {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
}

const TAU = 6.28318;

fn shape(id: f32, d: vec4f) -> vec3f {
    let t = u.a.x;
    let r = d.z;
    let q = d.w;
    if id > 6.5 { // a screen of dots
        return vec3f(d.x - .5, d.y - .5, 0.);
    }
    let m = fract(d.x + d.z * .731);
    let v = fract(d.y + d.w * .617);
    if id < 1.5 { // ring of ribbons
        let s = floor(m * 6.);
        let g = fract(m * 6.) * TAU;
        let w = floor(v * 13.) / 12. - .5;
        let f = g + t * .12;
        let ph = 2. * f + s * 1.05 + t * .25;
        let big = 1. + .13 * sin(3. * f + s * 1.7 + t * .4);
        let tube = .2 * cos(ph * .5 + s * 1.05);
        let k = big + tube + w * .5 * cos(ph);
        return vec3f(k * cos(g), k * sin(g), .2 * sin(ph * .5 + s) + w * .5 * sin(ph)) + (r - .5) * .012;
    }
    if id < 2.5 { // ribbons across the window
        let s = floor(m * 6.);
        let x = (fract(m * 6.) * 2. - 1.) * 2.9;
        let w = floor(v * 16.) / 15. - .5;
        let y = .34 * sin(x * 1.15 + t * .45 + s * .8) + .2 * sin(x * .5 - t * .3 + s * 2.1);
        let tw = sin(x * .75 + s * 1.3 + t * .28);
        return vec3f(x, y + (s - 2.5) * .3 + w * .62 * tw, w * .7 * cos(x * .75 + s * 1.3));
    }
    if id < 3.5 { // blob
        let z = 2. * v - 1.;
        let l = m * TAU;
        let k = sqrt(max(0., 1. - z * z));
        let p = vec3f(k * cos(l), z, k * sin(l));
        let n = sin(p.x * 3. + t * .8) + sin(p.y * 4. - t * .6) + sin(p.z * 3.5 + t * .5);
        return p * (1. + .1 * n);
    }
    if id < 4.5 { // galaxy
        // Two chances together: many stars in the middle of an arm, few at its edges.
        // (Not `r` itself, see the arrow: what sparkles would be one thin line.)
        let n = vec2f(fract(r * 13.7 + q * 5.1), fract(q * 17.3 + v * 9.1));
        if fract(q * 31.7 + r * 3.3) < .15 { // the core, round and dense
            let c = .46 * n.x * n.x + .02;
            let g = n.y * TAU - t * .16;
            return vec3f(cos(g) * c, (v - .5) * .26 * (.5 - c), sin(g) * c);
        }
        let aside = n.x + n.y - 1.;
        let far = pow(m, .6) * 1.75 + .03 + (n.x - .5) * .07;
        let arm = floor(v * 3.) * 2.094;
        // It turns as a whole. If the middle were faster, the arms would wind up into
        // thin lines within minutes.
        // On a small window the arms are wide, or they would look like lines; on a large
        // one they are slim. 560: there they are as wide as written here.
        let wide = clamp(560. / (u.c.y * u.size.y / u.b.w), .55, 1.6);
        let an = arm + far * 2.55 - t * .16 + aside * (.24 + .2 / (far + .5)) * wide;
        return vec3f(cos(an) * far, (q - .5) * .2 / (far + .5), sin(an) * far);
    }
    if id < 5.5 { // dust
        return vec3f((r - .5) * 5., (q - .5) * 2.9, (v - .5) * 2.6)
            + .12 * vec3f(sin(t * .3 + q * 40.), cos(t * .25 + v * 40.), sin(t * .2 + r * 30.));
    }
    // arrow pointing at a tray: a file
    // Not `r` itself: that also decides which dots sparkle, and they would
    // all end up in one line.
    let n = fract(r * 13.7 + q * 5.1);
    var g: vec2f;
    if m < .3 {
        g = vec2f((v - .5) * .42, .95 - n * 1.05);
    } else if m < .72 {
        let h = sqrt(n);
        g = vec2f((v - .5) * 1.5 * h, -.62 + h * .68);
    } else {
        g = vec2f((v - .5) * 1.9, -.86 - n * .2);
    }
    return vec3f(g, (q - .5) * .22);
}

fn ry(p: vec3f, a: f32) -> vec3f {
    let s = sin(a);
    let c = cos(a);
    return vec3f(c * p.x - s * p.z, p.y, s * p.x + c * p.z);
}
fn rx(p: vec3f, a: f32) -> vec3f {
    let s = sin(a);
    let c = cos(a);
    return vec3f(p.x, c * p.y + s * p.z, c * p.z - s * p.y);
}

fn turned(id: f32, d: vec4f) -> vec3f {
    let p = shape(id, d);
    let t = u.a.x;
    let mouse = u.at.xy * u.c.z;
    if id < 1.5 { return rx(ry(p, .3 * sin(t * .2) + mouse.x * .15), .35); }
    if id < 2.5 { return p; }
    if id < 3.5 { return ry(p, t * .15); }
    if id < 4.5 { return rx(p, -.95 + mouse.y * .1); }
    if id > 5.5 && id < 6.5 { return ry(p, .45 * sin(t * .5) + mouse.x * .25); }
    return p;
}

@vertex
fn vs(@builtin(vertex_index) corner: u32, @location(0) d: vec4f) -> Out {
    let t = u.a.x;
    let wide = u.size.x / u.size.y;
    let light = u.click.z;
    let energy = u.b.x;
    let strong = u.c.z;

    var m = clamp(u.a.y * 1.6 - d.z * .6, 0., 1.);
    m = m * m * (3. - 2. * m);
    var p = mix(turned(u.a.z, d), turned(u.a.w, d), m);
    p += sin(m * 3.14159) * .5 * vec3f(d.z - .5, d.w - .5, d.y - .5);

    // Pieces that have not arrived yet drift around the file.
    let arrow = step(5.5, u.a.w) * step(u.a.w, 6.5) * m;
    let loose = step(u.b.z, d.w) * arrow;
    let rn = fract(sin(vec3f(
        dot(d.xyz, vec3f(12.9, 78.2, 37.7)),
        dot(d.yzw, vec3f(39.3, 11.1, 83.1)),
        dot(d.zwx, vec3f(73.1, 52.2, 9.1)))) * 43758.5);
    p = mix(p, (rn - .5) * vec3f(3.1, 2.5, 1.)
        + .12 * vec3f(sin(t + rn.y * 30.), cos(t * .8 + rn.z * 30.), 0.), loose);

    let screen = mix(step(6.5, u.a.z), step(6.5, u.a.w), m);
    let per = 2.6 / (2.6 - p.z * .55);
    var s = u.at.zw + p.xy * u.c.y * per * vec2f(1. / wide, 1.);
    s = mix(s, p.xy * 2.06, screen);

    // The mouse pushes and stirs.
    let dm = (s - u.at.xy) * vec2f(wide, 1.);
    let l = length(dm);
    // A soft lens: the push grows with the distance from the mouse and fades
    // again, so dots make room but can never pile up at an edge. (That holds
    // as long as the strength stays below 2.2.)
    let push = exp(-l * l * 7.) * strong;
    let ripple = sin(l * 15. - t * 2.2) * .02 * exp(-l * l * 4.) * strong;
    s += (dm * push * .62 + dm / (l + .12) * ripple + vec2f(-dm.y, dm.x) * push * .22)
        * vec2f(1. / wide, 1.) * (1. - screen * .5);

    // A click sends a wave.
    let dc = (s - u.click.xy) * vec2f(wide, 1.);
    let lc = length(dc);
    let age = t - u.c.w;
    let front = (lc - age * .9) * 4.5;
    let ring = exp(-front * front) * max(0., 1. - age * .6) * step(0., age);
    s += dc / (lc + .15) * ring * .05 * vec2f(1. / wide, 1.);

    let spark = step(.99, d.z) * (1. - loose);
    let wave = .5 + .5 * sin(l * 9. - t * 1.6) * .6 + .5 * sin(p.x * 9. + t * .5) * sin(p.y * 7. - t * .4) * .8;
    let turn = fract(fract(d.x + d.z * .731) * 6.);
    let hot = u.b.y * (1. - smoothstep(.07, .13, abs(fract(turn + .46) - .5))) * (1. - screen);

    let cell = floor(d.xy * u.size.zw);
    let keep = step(cell.x % 2., .5) * step(cell.y % 2., .5);
    var size = (1.5 + .5 * d.w + spark * 1.7 * (.7 + .3 * sin(t * 2. + d.w * 60.)) + ring * .6) * per;
    // Spread over a large window, they would become dust.
    size *= clamp(sqrt(u.c.y * u.size.y / u.b.w / 260.), 1., 2.2);
    size = mix(size, (1.7 + 1.5 * max(0., wave) + 2.6 * exp(-l * l * 6.) * strong + 2. * ring) * keep, screen);

    let bright = mix(vec3f(1.), vec3f(.02, .07, .04), light);
    var k = mix(u.second.rgb, u.main.rgb, clamp(.5 + .6 * p.y + .35 * sin(d.x * TAU * 2. + t * .3), 0., 1.));
    k = mix(k, u.problem.rgb, hot);
    k = mix(k, bright, clamp(spark * .6 + push * .06 + ring * .2, 0., 1.));
    var al = (.2 + .34 * d.w + .14 * energy + spark * .45 + push * .06) * (.5 + .5 * per) * (1. - loose * .55);
    // The arrow is small, so its dots are closer together.
    al *= 1. - .35 * arrow * (1. - loose);
    al = mix(al, (.22 + .4 * exp(-l * l * 5.) * strong + .28 * max(0., wave) + ring * .4) * keep, screen);
    al *= u.c.x * mix(1., .85, light);

    let uv = vec2f(f32(corner & 1u), f32((corner >> 1u) & 1u)) * 2. - 1.;
    var out: Out;
    out.pos = vec4f(s + uv * size * u.b.w / u.size.xy, 0., 1.);
    out.color = vec4f(k, clamp(al, 0., 1.));
    out.uv = uv;
    return out;
}

@fragment
fn fs(i: Out) -> @location(0) vec4f {
    // Crisp: only the outermost part is smoothed.
    let a = 1. - smoothstep(.62, 1., length(i.uv));
    return vec4f(i.color.rgb, i.color.a * a);
}
