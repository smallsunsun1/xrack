// Shared by the forward surface and path integrator.
// Imageworks directional-albedo fit for Charlie with Ashikhmin visibility,
// from MaterialX 1.38's mx_microfacet_sheen.glsl. Horner form avoids a texture.
fn sheen_albedo(cosine: f32, alpha: f32) -> f32 {
    let numerator = 13.673 + cosine * (60.28956 * cosine - 68.78018)
        + alpha * (799.08825 - 905.00061 * cosine + 1086.96473 * alpha);
    let denominator = 1.0 + cosine * (61.57746 + 121.81241 * cosine)
        + alpha * (442.78211 + 2597.49308 * cosine + 3045.55075 * alpha);
    return clamp(numerator / denominator, 0.0, 1.0);
}

fn sheen_scattering(alpha: f32, nv: f32, nl: f32, nh: f32) -> f32 {
    let inverse = 1.0 / alpha;
    let distribution = (2.0 + inverse) * pow(max(0.0, 1.0 - nh * nh), 0.5 * inverse)
        * 0.15915494309;
    return distribution / max(4.0 * (nv + nl - nv * nl), 1e-5);
}

struct ThinFilm {
    strength: f32,
    ior: f32,
    thickness: f32,
}

fn film_edge(cosine: f32) -> f32 {
    let edge = 1.0 - cosine;
    let square = edge * edge;
    return square * square * edge;
}

// Belcour and Barla's two-interface thin-film model, with the CIE fits in
// the KHR_materials_iridescence appendix. The fitted bands below use nm.
fn film_harmonics(path_nm: f32, phase_sign: vec3<f32>) -> mat2x3<f32> {
    let strength = vec4(0.8465900, 1.0002219, 1.0011225, 0.1538683);
    let decay = exp(-(path_nm * path_nm) * vec4(1.708547e-7, 3.673309e-7, 2.610352e-7, 1.787662e-7));
    let wave = cos(path_nm * vec4(0.0105620345, 0.0112802026, 0.0138757864, 0.0140737068));
    let first = strength * decay * wave;
    // Double-angle cosine and the fourth power of Gaussian attenuation
    // reuse the evaluations from the first harmonic.
    let decay_squared = decay * decay;
    let second = strength * (decay_squared * decay_squared) * (2.0 * wave * wave - vec4(1.0));
    let xyz_to_rgb = mat3x3<f32>(
        vec3(3.2404542, -0.9692660, 0.0556434),
        vec3(-1.5371385, 1.8760108, -0.2040259),
        vec3(-0.4985314, 0.0415560, 1.0572252),
    );
    return mat2x3(
        xyz_to_rgb * (phase_sign * (first.xyz + vec3(first.w, 0.0, 0.0))),
        xyz_to_rgb * (second.xyz + vec3(second.w, 0.0, 0.0)),
    );
}

fn film_reflectance(film: ThinFilm, cosine: f32, base_f0: vec3<f32>) -> vec3<f32> {
    let eta = mix(1.0, film.ior, smoothstep(0.0, 0.03, film.thickness));
    let inverse_eta = 1.0 / eta;
    let inside_cosine = sqrt(max(0.0, 1.0 - (1.0 - cosine * cosine) * inverse_eta * inverse_eta));
    let outer_ratio = 1.0 - 2.0 / (eta + 1.0);
    let front = mix(outer_ratio * outer_ratio, 1.0, film_edge(cosine));
    let root_f0 = sqrt(clamp(base_f0, vec3(0.0), vec3(0.9999)));
    let substrate = (vec3(1.0) + root_f0) / (vec3(1.0) - root_f0);
    let inner_ratio = (substrate - vec3(eta)) / (substrate + vec3(eta));
    let back = mix(inner_ratio * inner_ratio, vec3(1.0), film_edge(inside_cosine));

    let product = clamp(front * back, vec3(1e-5), vec3(0.9999));
    let repeated = sqrt(product);
    let transmittance = 1.0 - front;
    let internal = transmittance * transmittance * back / (vec3(1.0) - product);
    let average = vec3(front) + internal;

    // At long paths the interference terms vanish. Limiting the product
    // before multiplying also keeps large finite material inputs safe.
    let optical_index = eta * inside_cosine;
    let half_path = min(film.thickness, 20000.0 / max(optical_index, 1e-20)) * optical_index;
    let path = 2.0 * half_path;
    if path >= 20000.0 {
        return clamp(average, vec3(0.0), vec3(1.0));
    }
    // A phase shift of pi negates the first harmonic and leaves the second unchanged.
    let phase_sign = select(vec3(-1.0), vec3(1.0), substrate < vec3(eta));
    let harmonics = film_harmonics(path, phase_sign);
    let first = (internal - vec3(transmittance)) * repeated;
    let spectrum = average + 2.0 * first * (harmonics[0] + repeated * harmonics[1]);
    return clamp(spectrum, vec3(0.0), vec3(1.0));
}

struct FilmReflection {
    specular: vec3<f32>,
    diffuse: f32,
}

// A metal/dielectric blend mixes the two *responses*. Computing one
// effective index from a mixed F0 changes the interference wavelengths.
fn film_response(film: ThinFilm, cosine: f32, metallic: f32, dielectric_f0: vec3f,
                 metal_f0: vec3f, dielectric_bare: vec3f, metal_bare: vec3f) -> FilmReflection {
    var dielectric = vec3f(0.);
    var conductor = vec3f(0.);
    var diffuse = 1.;
    if metallic < 1. {
        dielectric = mix(dielectric_bare,film_reflectance(film,cosine,dielectric_f0),film.strength);
        diffuse = 1. - max(dielectric.r,max(dielectric.g,dielectric.b));
    }
    if metallic > 0. {
        conductor = mix(metal_bare,film_reflectance(film,cosine,metal_f0),film.strength);
    }
    return FilmReflection(mix(dielectric,conductor,metallic),diffuse);
}
