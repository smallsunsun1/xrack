// Both paths use the same conservative one-pixel guard and mip address.
fn depth_bounds(lo:vec2f,hi:vec2f)->vec2f{
    let size=depth_extent();
    let min_pixel=vec2f(lo.x,-hi.y)*0.5+0.5;
    let max_pixel=vec2f(hi.x,-lo.y)*0.5+0.5;
    var a=vec2u(clamp(floor(min_pixel*vec2f(size))-1.,vec2f(0.),vec2f(size-1u)));
    var b=vec2u(clamp(ceil(max_pixel*vec2f(size))+1.,vec2f(0.),vec2f(size-1u)));
    var width=size;
    var offset=0u;
    loop {
        a/=2u;b/=2u;
        width=(width+1u)/2u;
        if all(b-a<=vec2u(1u)){break;}
        offset+=width.x*width.y;
    }
    let top=offset+width.x*a.y;
    let bottom=offset+width.x*b.y;
    let tl=pyramid[top+a.x];
    let tr=pyramid[top+b.x];
    let bl=pyramid[bottom+a.x];
    let br=pyramid[bottom+b.x];
    return vec2f(min(min(tl.x,tr.x),min(bl.x,br.x)),max(max(tl.y,tr.y),max(bl.y,br.y)));
}
