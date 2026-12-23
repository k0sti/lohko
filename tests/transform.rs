use atom::Transform;

const SIZE: u16 = 1 << 15;

fn determinant(t: Transform) -> i32 {
    let mut m = [[0; 3]; 3];
    for (i, axis) in t.axes().into_iter().enumerate() {
        let axis = axis as usize;
        m[axis][i] = if t.flips()[axis] { -1 } else { 1 };
    }
    (0..3)
        .map(|i| {
            m[0][i]
                * (m[1][(i + 1) % 3] * m[2][(i + 2) % 3] - m[1][(i + 2) % 3] * m[2][(i + 1) % 3])
        })
        .sum()
}

#[test]
fn transforms_are_the_symmetries_of_a_cube() {
    let corner = |octant: u8| [0, 1, 2].map(|a| (octant >> a & 1) as u16 * SIZE);
    let all: Vec<_> = Transform::all().collect();
    assert_eq!((all.len(), Transform::upright().count()), (48, 8));
    assert_eq!(all.iter().filter(|t| t.mirrors()).count(), 24);
    for &a in &all {
        assert_eq!(Transform::new(a.axes(), a.flips()), Some(a));
        assert_eq!(Transform::from_code(a.code()), Some(a));
        assert_eq!(a.after(a.inverse()), Transform::IDENTITY);
        assert_eq!(a.inverse().after(a), Transform::IDENTITY);
        assert_eq!(a.mirrors(), determinant(a) < 0);
        for octant in 0..8 {
            assert_eq!(a.point(corner(octant), SIZE), corner(a.octant(octant)));
            for side in 0..6 {
                let on = |o: u8, side: u8| o >> (side / 2) & 1 == side & 1;
                assert_eq!(on(octant, side), on(a.octant(octant), a.side(side)));
            }
        }
        for &b in &all {
            let p = [1, 20, 300];
            assert_eq!(a.after(b).point(p, SIZE), a.point(b.point(p, SIZE), SIZE));
            for octant in 0..8 {
                assert_eq!(a.after(b).octant(octant), a.octant(b.octant(octant)));
            }
        }
    }
    assert!(Transform::from_code(48).is_none());
    assert!(Transform::new([0, 0, 1], [false; 3]).is_none());
}
