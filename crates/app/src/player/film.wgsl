// The film on the page: where it lies, and how its colours are changed.
struct Look {
    place: vec4f,  // size, middle
    film: vec4f,   // one dot of it, quarters of a turn, mirrored
    light: vec4f,  // brightness, contrast, saturation, gamma
    tint: vec4f,   // hue, sharpness, warmth, sepia
    flags: vec4f,  // the page wants linear light, anything is changed
}
@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var film: texture_2d<f32>;
@group(0) @binding(2) var smooth_: sampler;

struct Out { @builtin(position) at: vec4f, @location(0) uv: vec2f }

@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2f(f32(i & 1u), f32(i >> 1u));
    let at = (p * 2. - 1.) * look.place.xy + look.place.zw;
    var q = p;
    if look.film.w > 0.5 { q.x = 1. - q.x; } // left and right as the person sees them
    var uv = q;
    let turn = i32(look.film.z);
    if turn == 1 { uv = vec2f(q.y, 1. - q.x); }
    if turn == 2 { uv = 1. - q; }
    if turn == 3 { uv = vec2f(1. - q.y, q.x); }
    return Out(vec4f(at * vec2f(1., -1.), 0., 1.), uv);
}

fn dot_at(uv: vec2f) -> vec3f { return textureSampleLevel(film, smooth_, uv, 0.).rgb; }

@fragment fn fs(i: Out) -> @location(0) vec4f {
    var c = dot_at(i.uv);
    if look.flags.y > 0.5 {
        if look.tint.y > 0. {
            let x = vec2f(look.film.x, 0.);
            let y = vec2f(0., look.film.y);
            let a = dot_at(i.uv + x);
            let b = dot_at(i.uv - x);
            let d = dot_at(i.uv + y);
            let e = dot_at(i.uv - y);
            // Never brighter or darker than what is around, or edges get a halo.
            let low = min(c, min(min(a, b), min(d, e)));
            let high = max(c, max(max(a, b), max(d, e)));
            c = clamp(c + (c - (a + b + d + e) / 4.) * look.tint.y * 2., low, high);
        }
        c = pow(max(c, vec3f(0.)), vec3f(1. / look.light.w));
        c = (c - 0.5) * look.light.y + 0.5 + look.light.x * 0.5;
        // Turn the colours around the grey line.
        let k = vec3f(0.57735);
        let cs = cos(look.tint.x);
        c = c * cs + cross(k, c) * sin(look.tint.x) + k * dot(k, c) * (1. - cs);
        let grey = vec3f(dot(c, vec3f(0.2126, 0.7152, 0.0722)));
        c = mix(grey, c, look.light.z);
        c = mix(c, grey * vec3f(1.15, 0.95, 0.7), look.tint.w);
        c *= vec3f(1. + look.tint.z * 0.2, 1., 1. - look.tint.z * 0.25);
        c = clamp(c, vec3f(0.), vec3f(1.));
    }
    if look.flags.x > 0.5 {
        c = select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
    }
    return vec4f(c, 1.);
}
