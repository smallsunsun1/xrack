// Two packed words cover eight crossings, the path depth limit. The
// least significant byte holds the current medium. Code zero denotes air.
// Only an actual transmission commits the proposed change of medium.
struct DielectricBoundary {
    eta:f32, relative:f32, entering:bool, after:vec2u,
}
fn pt_index(code:u32)->f32 {
    return 1.+f32(max(code&255u,1u)-1u)/40.;
}
fn pt_boundary(stack:vec2u,code:u32,entering:bool)->DielectricBoundary {
    let current=pt_index(stack.x);
    let material=pt_index(code);
    if entering {
        let after=vec2u((stack.x<<8u)|code,(stack.y<<8u)|(stack.x>>24u));
        return DielectricBoundary(current/material,material/current,true,after);
    }
    if (stack.x&255u)!=code {
        // A camera can start in a volume. An unmatched back face must not
        // pop a different medium, e.g. an open pane inside a closed shell.
        return DielectricBoundary(material/current,material/current,false,stack);
    }
    let after=vec2u((stack.x>>8u)|(stack.y<<24u),stack.y>>8u);
    let outside=pt_index(after.x);
    return DielectricBoundary(current/outside,current/outside,false,after);
}
struct DielectricRay {direction:vec3f, media:vec2u, transmitted:bool}
fn pt_dielectric(stack:vec2u,boundary:DielectricBoundary,incident:vec3f,n:vec3f,g:vec3f)->DielectricRay {
    var wi=refract(incident,n,boundary.eta);
    if dot(wi,wi)>.5 && dot(wi,g)>=0. {
        // Do not let a bump on the interface send a transmitted ray back
        // into the incident volume with the wrong index of refraction.
        wi=refract(incident,g,boundary.eta);
    }
    if dot(wi,wi)>.5 {return DielectricRay(wi,boundary.after,true);}
    wi=reflect(incident,n);
    if dot(wi,g)<=0. {wi=reflect(incident,g);}
    return DielectricRay(wi,stack,false);
}
