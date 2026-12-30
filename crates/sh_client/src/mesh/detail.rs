use super::{FACES, MeshData, Vec3, emit_quad};

//同朝向的体素面沿两个切向轴合并，不移动轮廓或骨骼枢轴。
struct Patch {
    min: Vec3,
    max: Vec3,
    color: Vec3,
    ao: [f32; 4],
    spec: f32,
}

impl Patch {
    //近景只合并完全同色、平光的面。远景允许同一色系内的小幅明暗变化。
    fn join(&mut self, next: &Self, axis: usize, far: bool) -> bool {
        if self.spec != next.spec || self.max[axis] != next.min[axis] {
            return false;
        }
        for i in 0..3 {
            if i != axis && (self.min[i] != next.min[i] || self.max[i] != next.max[i]) { return false; }
        }
        if far {
            if (self.color - next.color).abs().max_element() > 0.14 { return false; }
            let weight = (next.max[axis] - next.min[axis]) / (next.max[axis] - self.min[axis]);
            self.color = self.color.lerp(next.color, weight);
            let ao = self.ao.iter().sum::<f32>() * 0.25;
            self.ao = [ao + (next.ao.iter().sum::<f32>() * 0.25 - ao) * weight; 4];
        } else if self.color != next.color || self.ao != next.ao || self.ao != [self.ao[0]; 4] {
            return false;
        }
        self.max[axis] = next.max[axis];
        true
    }
}

//仅在上传前处理由体素四边形组成的模型，先合并连续行，再合并等宽的行。
pub(crate) fn compact_faces(source: &MeshData, far: bool) -> MeshData {
    let mut faces: [Vec<Patch>; 6] = Default::default();
    for q in source.vertices.chunks_exact(4) {
        let normal = q[0].normal.map(|v| v as i32);
        let face = FACES.iter().position(|f| f.normal == normal).unwrap();
        let (a, b) = (Vec3::from(q[0].position), Vec3::from(q[2].position));
        faces[face].push(Patch {
            min: a.min(b), max: a.max(b), color: q[0].color.into(),
            ao: std::array::from_fn(|i| q[i].ao_spec[0]), spec: q[0].ao_spec[1],
        });
    }
    let mut result = MeshData::default();
    for (index, patches) in faces.iter_mut().enumerate() {
        let face = &FACES[index];
        let axis = |v: [i32; 3]| v.iter().position(|&x| x != 0).unwrap();
        let (d, u, v) = (axis(face.normal), axis(face.u_axis), axis(face.v_axis));
        for (across, row) in [(u, v), (v, u)] {
            patches.sort_unstable_by(|a, b| a.min[d].total_cmp(&b.min[d])
                .then_with(|| a.min[row].total_cmp(&b.min[row]))
                .then_with(|| a.max[row].total_cmp(&b.max[row]))
                .then_with(|| a.min[across].total_cmp(&b.min[across])));
            patches.dedup_by(|next, prev| prev.join(next, across, far));
        }
        for p in patches {
            emit_quad(&mut result, p.min, p.max, face, p.color.to_array(), p.ao, p.spec);
        }
    }
    result
}
