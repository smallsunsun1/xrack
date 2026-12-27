// Direct diffuse response of a locally spherical surface. Integrate the
// positive incident cosine over a ring instead of sampling a single normal.
// RGB distances are in units of the local radius of curvature.
fn skin_ring(mu: f32, distance: vec3<f32>) -> vec3<f32> {
    let theta = min(distance, vec3(3.14159265));
    let a = cos(theta) * mu;
    let b = sin(theta) * sqrt(max(0.0, 1.0 - mu * mu));
    let angle = acos(clamp(-a / max(b, vec3(1e-6)), vec3(-1.0), vec3(1.0)));
    return max(vec3(0.0), (a * angle + b * sin(angle)) / 3.14159265);
}

fn scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse {
    let surface = input.shading.surface;
    let radius = clamp(input.shading.material.parameters.xyz, vec3(0.0), vec3(0.5));
    let mu = clamp(dot(surface.normal, input.direction), -1.0, 1.0);
    // Equal-probability quadrature for the short and long exponential
    // terms in a normalized diffusion profile. The weights sum to one.
    var diffuse = vec3(0.0);
    for (var tap = 0; tap < 6; tap += 1) {
        let r = -log(1.0 - (f32(tap) + 0.5) / 6.0) * radius;
        diffuse += (skin_ring(mu, r) + 3.0 * skin_ring(mu, 3.0 * r)) / 24.0;
    }
    // Replace the Lambert cosine. The renderer applies shadow, attenuation
    // and light color once, after this function, and keeps specular sharp.
    let albedo = surface.base_color * (1.0 - surface.metallic);
    let correction = (diffuse - max(mu, 0.0)) * albedo * (1.0 - input.fresnel) / 3.14159265;
    return XrLightResponse(max(vec3(0.0), response.diffuse + correction), response.specular);
}
