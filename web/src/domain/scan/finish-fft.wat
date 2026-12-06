(module
  (memory (export "mem") 5)

  (func $swap (param $a i32) (param $b i32)
    (local $v v128)
    (local.set $v (v128.load (local.get $a)))
    (v128.store (local.get $a) (v128.load (local.get $b)))
    (v128.store (local.get $b) (local.get $v)))

  (func $product (param $r v128) (param $i v128) (param $c v128) (param $s v128)
    (result v128 v128)
    (f64x2.sub (f64x2.mul (local.get $r) (local.get $c)) (f64x2.mul (local.get $i) (local.get $s)))
    (f64x2.add (f64x2.mul (local.get $i) (local.get $c)) (f64x2.mul (local.get $r) (local.get $s))))

  (func $promoteHigh (param $v v128) (result v128)
    (f64x2.promote_low_f32x4
      (i8x16.shuffle 8 9 10 11 12 13 14 15 8 9 10 11 12 13 14 15 (local.get $v) (local.get $v))))

  (func $pack (param $lo v128) (param $hi v128) (result v128)
    (i8x16.shuffle 0 1 2 3 4 5 6 7 16 17 18 19 20 21 22 23
      (f32x4.demote_f64x2_zero (local.get $lo)) (f32x4.demote_f64x2_zero (local.get $hi))))

  ;; Keep JavaScript's double intermediates for nontrivial twiddles, rounding only at the grid stores.
  (func $butterfly (param $a i32) (param $b i32)
    (param $unity i32) (param $c v128) (param $s v128)
    (local $ai i32) (local $bi i32)
    (local $ur v128) (local $ui v128) (local $vr v128) (local $vi v128)
    (local $r0 v128) (local $i0 v128) (local $r1 v128) (local $i1 v128)
    (local.set $ai (i32.add (local.get $a) (i32.const 65536)))
    (local.set $bi (i32.add (local.get $b) (i32.const 65536)))
    (local.set $ur (v128.load (local.get $a)))
    (local.set $ui (v128.load (local.get $ai)))
    (local.set $vr (v128.load (local.get $b)))
    (local.set $vi (v128.load (local.get $bi)))
    (if (local.get $unity) (then
      (v128.store (local.get $a) (f32x4.add (local.get $ur) (local.get $vr)))
      (v128.store (local.get $ai) (f32x4.add (local.get $ui) (local.get $vi)))
      (v128.store (local.get $b) (f32x4.sub (local.get $ur) (local.get $vr)))
      (v128.store (local.get $bi) (f32x4.sub (local.get $ui) (local.get $vi)))
      (return)))
    (call $product (f64x2.promote_low_f32x4 (local.get $vr))
      (f64x2.promote_low_f32x4 (local.get $vi)) (local.get $c) (local.get $s))
    (local.set $i0)
    (local.set $r0)
    (call $product (call $promoteHigh (local.get $vr))
      (call $promoteHigh (local.get $vi))
      (local.get $c) (local.get $s))
    (local.set $i1)
    (local.set $r1)
    (v128.store (local.get $a) (call $pack
      (f64x2.add (f64x2.promote_low_f32x4 (local.get $ur)) (local.get $r0))
      (f64x2.add (call $promoteHigh (local.get $ur)) (local.get $r1))))
    (v128.store (local.get $ai) (call $pack
      (f64x2.add (f64x2.promote_low_f32x4 (local.get $ui)) (local.get $i0))
      (f64x2.add (call $promoteHigh (local.get $ui)) (local.get $i1))))
    (v128.store (local.get $b) (call $pack
      (f64x2.sub (f64x2.promote_low_f32x4 (local.get $ur)) (local.get $r0))
      (f64x2.sub (call $promoteHigh (local.get $ur)) (local.get $r1))))
    (v128.store (local.get $bi) (call $pack
      (f64x2.sub (f64x2.promote_low_f32x4 (local.get $ui)) (local.get $i0))
      (f64x2.sub (call $promoteHigh (local.get $ui)) (local.get $i1)))))

  ;; The 128×128 grids are one page each, with imaginary immediately after real.
  ;; $tables holds 128 u16 bit-reversed row indices, then 64 f64 cosines and 64 f64 sines.
  ;; The last vector can cover extra columns because each lane transforms its column independently.
  (func (export "columns") (param $grid i32) (param $tables i32) (param $columns i32) (param $sign f64)
    (local $row i32) (local $reverse i32) (local $a i32) (local $b i32) (local $x i32)
    (local $width i32) (local $half i32) (local $k i32) (local $angle i32)
    (local $c v128) (local $s v128)
    (local.set $width (i32.shl (local.get $columns) (i32.const 2)))
    (local.set $row (i32.const 1))
    (loop $reorder
      (local.set $reverse (i32.load16_u (i32.add (local.get $tables) (i32.shl (local.get $row) (i32.const 1)))))
      (if (i32.gt_u (local.get $reverse) (local.get $row)) (then
        (local.set $a (i32.add (local.get $grid) (i32.shl (local.get $row) (i32.const 9))))
        (local.set $b (i32.add (local.get $grid) (i32.shl (local.get $reverse) (i32.const 9))))
        (local.set $x (i32.const 0))
        (loop $swapColumns
          (call $swap (i32.add (local.get $a) (local.get $x)) (i32.add (local.get $b) (local.get $x)))
          (call $swap (i32.add (i32.add (local.get $a) (local.get $x)) (i32.const 65536))
            (i32.add (i32.add (local.get $b) (local.get $x)) (i32.const 65536)))
          (local.set $x (i32.add (local.get $x) (i32.const 16)))
          (br_if $swapColumns (i32.lt_u (local.get $x) (local.get $width))))))
      (local.set $row (i32.add (local.get $row) (i32.const 1)))
      (br_if $reorder (i32.lt_u (local.get $row) (i32.const 128))))

    (local.set $half (i32.const 1))
    (loop $stages
      (local.set $k (i32.const 0))
      (loop $twiddles
        (local.set $angle (i32.div_u (i32.shl (local.get $k) (i32.const 9)) (local.get $half)))
        (local.set $c (f64x2.splat (f64.load offset=256 (i32.add (local.get $tables) (local.get $angle)))))
        (local.set $s (f64x2.splat (f64.mul (local.get $sign)
          (f64.load offset=768 (i32.add (local.get $tables) (local.get $angle))))))
        (local.set $row (local.get $k))
        (loop $pairs
          (local.set $a (i32.add (local.get $grid) (i32.shl (local.get $row) (i32.const 9))))
          (local.set $b (i32.add (local.get $a) (i32.shl (local.get $half) (i32.const 9))))
          (local.set $x (i32.const 0))
          (loop $lanes
            (call $butterfly (i32.add (local.get $a) (local.get $x))
              (i32.add (local.get $b) (local.get $x))
              (i32.eqz (local.get $k)) (local.get $c) (local.get $s))
            (local.set $x (i32.add (local.get $x) (i32.const 16)))
            (br_if $lanes (i32.lt_u (local.get $x) (local.get $width))))
          (local.set $row (i32.add (local.get $row) (i32.shl (local.get $half) (i32.const 1))))
          (br_if $pairs (i32.lt_u (local.get $row) (i32.const 128))))
        (local.set $k (i32.add (local.get $k) (i32.const 1)))
        (br_if $twiddles (i32.lt_u (local.get $k) (local.get $half))))
      (local.set $half (i32.shl (local.get $half) (i32.const 1)))
      (br_if $stages (i32.lt_u (local.get $half) (i32.const 128)))))

  (func (export "transpose") (param $grid i32)
    (local $y i32) (local $x i32) (local $a i32) (local $b i32) (local $v i32)
    (local.set $y (i32.const 4))
    (loop $rows
      (local.set $x (i32.const 0))
      (loop $cols
        (local.set $a (i32.add (i32.add (local.get $grid) (i32.shl (local.get $y) (i32.const 7))) (local.get $x)))
        (local.set $b (i32.add (i32.add (local.get $grid) (i32.shl (local.get $x) (i32.const 7))) (local.get $y)))
        (local.set $v (i32.load (local.get $a)))
        (i32.store (local.get $a) (i32.load (local.get $b)))
        (i32.store (local.get $b) (local.get $v))
        (local.set $x (i32.add (local.get $x) (i32.const 4)))
        (br_if $cols (i32.lt_u (local.get $x) (local.get $y))))
      (local.set $y (i32.add (local.get $y) (i32.const 4)))
      (br_if $rows (i32.lt_u (local.get $y) (i32.const 512)))))

  ;; photo × conjugate(template); use double products before rounding to the f32 grid.
  (func (export "multiply") (param $photo i32) (param $template i32)
    (local $end i32) (local $ti i32) (local $corrR v128) (local $corrI v128)
    (local.set $end (i32.add (local.get $template) (i32.const 65536)))
    (loop $bins
      (local.set $ti (i32.add (local.get $template) (i32.const 65536)))
      (call $product
        (f64x2.promote_low_f32x4 (v128.load64_zero (local.get $photo)))
        (f64x2.promote_low_f32x4 (v128.load64_zero offset=65536 (local.get $photo)))
        (f64x2.promote_low_f32x4 (v128.load64_zero (local.get $template)))
        (f64x2.neg (f64x2.promote_low_f32x4 (v128.load64_zero (local.get $ti)))))
      (local.set $corrI)
      (local.set $corrR)
      (v128.store64_lane 0 (local.get $template) (f32x4.demote_f64x2_zero (local.get $corrR)))
      (v128.store64_lane 0 (local.get $ti) (f32x4.demote_f64x2_zero (local.get $corrI)))
      (local.set $photo (i32.add (local.get $photo) (i32.const 8)))
      (local.set $template (i32.add (local.get $template) (i32.const 8)))
      (br_if $bins (i32.lt_u (local.get $template) (local.get $end)))))
)
