// Advect two intersecting wave trains along the local channel. UV0 carries
// bank proximity and local flow direction, independent of scene textures.
fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    let p = input.world_position.xz;
    let t = input.instance_data.x;
    let bank = clamp(input.uv0.x,0.0,1.0);
    let flow = normalize(vec2(input.uv0.y, 1.0));
    let q = p - flow * (t * 0.86);
    let warp = sin(q.y*2.2 + 1.8*cos(q.x*4.1+q.y*1.6)) + 0.65*sin(q.x*6.5-q.y*3.3);
    let bend = 2.6*warp + sin(q.x*9.8 + t*0.4);
    let fronts = vec3(dot(q,vec2(10.1,4.5)) + bend, dot(q,vec2(-7.4,11.0)) + t*1.31 - 1.4*warp,
                      dot(q,vec2(19.5,8.7)) + 1.8*bend - t*0.9);
    let waves = sin(fronts);
    let slope = cos(fronts);
    let ripple = dot(waves,vec3(0.45,0.3,0.25));
    let n = normalize(vec3(dot(slope,vec3(0.135,-0.085,0.044)),1.0,dot(slope,vec3(0.09,0.11,0.055))));
    let view = normalize(input.view_direction);
    let sky = pow(1.0 - clamp(dot(view,n),0.0,1.0),3.0);
    let glint = pow(max(0.0,dot(n,normalize(vec3(-0.17,1.0,0.12)))),92.0);
    let foam = smoothstep(0.65,0.99,bank + ripple*0.34) * (0.5+0.5*waves.z);
    var water = surface;
    water.normal = n;
    water.base_color = mix(vec3(0.009,0.068,0.096),vec3(0.037,0.183,0.158),bank) * (1.0+0.21*ripple);
    water.roughness = 0.30 + 0.17*foam;
    water.metallic = 0.0;
    water.emissive = vec3(0.19,0.36,0.51)*(0.042+sky*1.2) + vec3(0.48,0.79,0.84)*(0.235*foam + 0.135*glint);
    return water;
}
