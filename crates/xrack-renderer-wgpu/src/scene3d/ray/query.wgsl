@group(0) @binding(3) var accel: acceleration_structure;

fn intersect(p:vec3f,d:vec3f,limit:f32,mask:u32)->Hit {
    var rq:ray_query;
    rayQueryInitialize(&rq,accel,RayDesc(0u,mask,0.001,limit,p,d));
    while rayQueryProceed(&rq) {}
    let hit=rayQueryGetCommittedIntersection(&rq);
    if hit.kind==0u { return miss(limit); }
    let id=hit.instance_custom_data;
    return Hit(hit.t,id,rows[id].span.x+hit.primitive_index);
}
