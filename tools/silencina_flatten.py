# Bake the scene into world-space parts, fix the upside-down sliding door, drop duplicates.
import trimesh, numpy as np, sys, pickle
s=trimesh.load(sys.argv[1], force='scene')
g=s.graph
parts=[]; seen=set()
for name in g.nodes_geometry:
    T,geom=g[name]
    m=s.geometry[geom].copy(); m.apply_transform(T)
    p=name; grp=''
    while True:
        par=g.transforms.parents.get(p)
        if par is None or par==g.base_frame: break
        if not par.startswith('RootNode'): grp=par
        p=par
    b=m.bounds
    key=(len(m.faces), tuple(np.round(b.flatten(),2)))
    if key in seen: continue
    seen.add(key)
    if b[1][1] < 0.1:  # placed upside down on the wrong side: turn it 180 degrees about the long axis... (x->-x, y->-y)
        R=np.diag([-1,-1,1,1.0]); m.apply_transform(R)
    parts.append((name,grp,np.asarray(m.vertices,np.float32),np.asarray(m.faces,np.int32)))
pickle.dump(parts,open(sys.argv[2],'wb'))
print(len(parts), sum(len(p[3]) for p in parts))
