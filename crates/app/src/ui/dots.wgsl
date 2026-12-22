// Thousands of dots that form one shape and flow with the speed of the downloads.
// `home` says where each belongs right now. `move_dots` pulls it there with a spring, and
// remembers place and speed from picture to picture; `vs` and `fs` draw it.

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
    // click, light theme 0/1, real pixels per point
    click: vec4f,
    main: vec4f,
    second: vec4f,
    problem: vec4f,
    // softest spring, stiffest spring, what is left of the speed, reach of the pointer
    spring: vec4f,
    // push of the pointer, burst, weakest and strongest share of the burst
    force: vec4f,
    // smallest and largest dot, how far a shape may move by itself in one picture, unused
    dot: vec4f,
    // pointer (-1..1), is it there 0/1, unused
    pointer: vec4f,
    // pictures at 60 a second since the last step, start anew 0/1, burst 0/1, new shape 0/1
    step: vec4f,
}
@group(0) @binding(0) var<uniform> u: Scene;

struct Dot {
    // In points from the middle of the window, upwards.
    pos: vec2f,
    speed: vec2f,
    home: vec2f,
    unused: vec2f,
    // What `vs` needs to know of the shape: place in it (x, y), nearness, loose.
    look: vec4f,
}
@group(0) @binding(1) var<storage, read> cloud: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> dots: array<Dot>;

struct Out {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
    // From the middle of the dot, in real pixels, and its radius.
    @location(1) @interpolate(linear) uv: vec2f,
    @location(2) @interpolate(flat) radius: f32,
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

struct Home {
    // Where it is in the window, -1..1.
    s: vec2f,
    // Where it is in the shape.
    p: vec3f,
    // How near it is to the eye.
    per: f32,
    // It has not arrived yet and drifts around the file.
    loose: f32,
}

fn home(id: f32, d: vec4f) -> Home {
    let t = u.a.x;
    var p = turned(id, d);

    // Pieces that have not arrived yet drift around the file.
    let arrow = step(5.5, id) * step(id, 6.5);
    let loose = step(u.b.z, d.w) * arrow;
    let rn = fract(sin(vec3f(
        dot(d.xyz, vec3f(12.9, 78.2, 37.7)),
        dot(d.yzw, vec3f(39.3, 11.1, 83.1)),
        dot(d.zwx, vec3f(73.1, 52.2, 9.1)))) * 43758.5);
    p = mix(p, (rn - .5) * vec3f(3.1, 2.5, 1.)
        + .12 * vec3f(sin(t + rn.y * 30.), cos(t * .8 + rn.z * 30.), 0.), loose);

    let per = 2.6 / (2.6 - p.z * .55);
    let wide = u.size.x / u.size.y;
    var s = u.at.zw + p.xy * u.c.y * per * vec2f(1. / wide, 1.);
    s = mix(s, p.xy * 2.06, step(6.5, id));
    return Home(s, p, per, loose);
}

// A number of its own for each dot, always the same.
fn own(d: vec4f, n: f32) -> f32 {
    return fract(sin(dot(d, vec4f(12.99, 78.23, 37.72, 93.99)) + n * 7.13) * 43758.55);
}

@compute @workgroup_size(64)
fn move_dots(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= arrayLength(&cloud) { return; }
    let d = cloud[id.x];
    let half = u.size.xy * .5;
    var o = dots[id.x];
    if u.step.y > .5 {
        let h = home(u.a.z, d).s * half;
        o = Dot(h, vec2f(0.), h, vec2f(0.), vec4f(0.));
    }
    let belongs = home(u.a.w, d);
    let h = belongs.s * half;
    o.look = vec4f(belongs.p.xy, belongs.per, belongs.loose);
    // The shape turns and flows by itself, and the dots go along with it. Springs alone
    // would always be a little late, and the shape would be smeared.
    let moved = h - o.home;
    if u.step.w < .5 && length(moved) < u.dot.z * max(u.step.x, .1) {
        o.pos += moved;
    }
    o.home = h;

    if u.step.z > .5 {
        let a = o.pos - u.click.xy * half;
        let l = length(a);
        let w = own(d, 3.) * TAU;
        let way = select(vec2f(cos(w), sin(w)), a / max(l, .001), l > .001);
        o.speed += way * u.force.y * mix(u.force.z, u.force.w, own(d, 1. + fract(u.c.w)));
    }

    // One picture at 60 a second is: speed += (home - pos) * k; speed *= keep; pos += speed.
    // That is a matrix; here it is raised to the power of the pictures that have gone by, so
    // half a picture twice is exactly one. The pointer moves the place of rest.
    let k = mix(u.spring.x, u.spring.y, own(d, 2.));
    let keep = u.spring.z;
    let root = sqrt(keep);
    let angle = acos(clamp((1. - keep * k + keep) / (2. * root), -.9999, .9999));
    let count = max(1., ceil(u.step.x));
    let n = u.step.x / count;
    let a = pow(root, n - 1.) * sin(n * angle) / sin(angle);
    let b = pow(root, n) * sin((n - 1.) * angle) / sin(angle);
    for (var i = 0.; i < count; i += 1.) {
        var rest = h;
        let away = o.pos - u.pointer.xy * half;
        let l = length(away);
        if u.pointer.z > .5 && l < u.spring.w {
            let w = own(d, 4.) * TAU;
            let way = select(vec2f(cos(w), sin(w)), away / max(l, .001), l > .001);
            rest += way * (1. - l / u.spring.w) * u.force.x / k;
        }
        let e = o.pos - rest;
        let v = o.speed;
        o.pos = rest + a * ((1. - keep * k) * e + keep * v) - b * e;
        o.speed = a * keep * (v - k * e) - b * v;
    }
    dots[id.x] = o;
}

@vertex
fn vs(
    @builtin(vertex_index) corner: u32,
    @location(0) d: vec4f,
    @location(1) now: vec4f,
    @location(2) look: vec4f,
) -> Out {
    return seen(corner, d, now.xy / (u.size.xy * .5), look);
}

// For cards that cannot move the dots: everybody is at home.
@vertex
fn vs_home(@builtin(vertex_index) corner: u32, @location(0) d: vec4f) -> Out {
    let h = home(u.a.w, d);
    return seen(corner, d, h.s, vec4f(h.p.xy, h.per, h.loose));
}

// `look`: place in the shape (x, y), nearness, loose.
fn seen(corner: u32, d: vec4f, s: vec2f, look: vec4f) -> Out {
    let t = u.a.x;
    let wide = u.size.x / u.size.y;
    let light = u.click.z;
    let energy = u.b.x;
    let strong = u.c.z;

    // How far the look of the new shape has come: size and brightness only.
    var m = clamp(u.a.y * 1.6 - d.z * .6, 0., 1.);
    m = m * m * (3. - 2. * m);
    let screen = mix(step(6.5, u.a.z), step(6.5, u.a.w), m);
    let p = look.xy;
    let per = look.z;
    let loose = look.w;
    let arrow = step(5.5, u.a.w) * step(u.a.w, 6.5);

    // A soft light around the mouse, and a wave of light from a click.
    let l = length((s - u.at.xy) * vec2f(wide, 1.));
    let push = exp(-l * l * 7.) * strong;
    let lc = length((s - u.click.xy) * vec2f(wide, 1.));
    let age = t - u.c.w;
    let front = (lc - age * .9) * 4.5;
    let ring = exp(-front * front) * max(0., 1. - age * .6) * step(0., age);

    let spark = step(.99, d.z) * (1. - loose);
    let wave = .5 + .5 * sin(l * 9. - t * 1.6) * .6 + .5 * sin(p.x * 9. + t * .5) * sin(p.y * 7. - t * .4) * .8;
    let turn = fract(fract(d.x + d.z * .731) * 6.);
    let hot = u.b.y * (1. - smoothstep(.07, .13, abs(fract(turn + .46) - .5))) * (1. - screen);

    let cell = floor(d.xy * u.size.zw);
    let keep = step(cell.x % 2., .5) * step(cell.y % 2., .5);
    // Fine dots, each a little different. What they used to cover more of the window with
    // they give as light, so that the shape is as bright as ever.
    var weight = (1.5 + .5 * d.w + spark * 1.7 * (.7 + .3 * sin(t * 2. + d.w * 60.)) + ring * .6) * per;
    weight *= clamp(sqrt(u.c.y * u.size.y / u.b.w / 260.), 1., 2.2) * u.b.w;
    let fine = clamp(mix(u.dot.x, u.dot.y, max(d.w, spark)) * per, u.dot.x, u.dot.y);
    let grid = (1.7 + 1.5 * max(0., wave) + 2.6 * exp(-l * l * 6.) * strong + 2. * ring) * keep * u.b.w;
    let size = mix(fine, grid * .81, screen);

    let bright = mix(vec3f(1.), vec3f(.02, .07, .04), light);
    var k = mix(u.second.rgb, u.main.rgb, clamp(.5 + .6 * p.y + .35 * sin(d.x * TAU * 2. + t * .3), 0., 1.));
    k = mix(k, u.problem.rgb, hot);
    k = mix(k, bright, clamp(spark * .6 + push * .06 + ring * .2, 0., 1.));
    var al = (.2 + .34 * d.w + .14 * energy + spark * .45 + push * .06) * (.5 + .5 * per) * (1. - loose * .55);
    // The arrow is small, so its dots are closer together.
    al *= 1. - .35 * arrow * (1. - loose);
    let more = .59 * weight * weight / (fine * fine);
    // On white they are ink and do not add up: there the eye sees the single dot.
    al *= mix(more, sqrt(more), light);
    al = mix(al, (.22 + .4 * exp(-l * l * 5.) * strong + .28 * max(0., wave) + ring * .4) * keep, screen);
    al *= u.c.x * mix(1., .85, light);

    // One pixel more than the dot, for its soft edge.
    let radius = size * .5 * u.click.w;
    let uv = (vec2f(f32(corner & 1u), f32((corner >> 1u) & 1u)) * 2. - 1.) * (radius + 1.);
    var out: Out;
    out.pos = vec4f(s + uv * 2. / (u.size.xy * u.click.w), 0., 1.);
    out.color = vec4f(k, clamp(al, 0., 1.));
    out.uv = uv;
    out.radius = radius;
    return out;
}

@fragment
fn fs(i: Out) -> @location(0) vec4f {
    // How much of this pixel the dot covers. It moves by parts of a pixel without a jump.
    let a = clamp(i.radius + .5 - length(i.uv), 0., 1.) * step(.01, i.radius);
    return vec4f(i.color.rgb, i.color.a * a);
}
