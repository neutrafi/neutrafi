use super::tests::bank_with_bands;
use super::*;

const ALLOC_RATE: u32 = 48_000;
const ALLOC_FRAMES: usize = 512;

fn alloc_signal_blocks(count: usize, burst_block: Option<usize>) -> Vec<Vec<f32>> {
    (0..count)
        .map(|block| {
            let mut samples = vec![0.0_f32; ALLOC_FRAMES * 2];
            for frame in 0..ALLOC_FRAMES {
                let index = block * ALLOC_FRAMES + frame;
                let t = index as f32 / ALLOC_RATE as f32;
                let mut left = 0.98 * (2.0 * std::f32::consts::PI * 997.0 * t).sin();
                let mut right = 0.95 * (2.0 * std::f32::consts::PI * 1499.0 * t + 0.5).sin();
                if burst_block == Some(block) && (128..384).contains(&frame) {
                    left = if (frame / 8) % 2 == 0 { 2.0 } else { -2.0 };
                    right = -left;
                }
                samples[frame * 2] = left;
                samples[frame * 2 + 1] = right;
            }
            samples
        })
        .collect()
}

fn split_alloc_blocks(blocks: &[Vec<f32>]) -> (Vec<Vec<f32>>, Vec<Vec<f32>>) {
    let mut left = Vec::with_capacity(blocks.len());
    let mut right = Vec::with_capacity(blocks.len());
    for block in blocks {
        left.push(block.iter().step_by(2).copied().collect());
        right.push(block.iter().skip(1).step_by(2).copied().collect());
    }
    (left, right)
}

#[test]
fn steady_processing_paths_do_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let bank = bank_with_bands(&[(80.0, 4.0, 2.0), (4_000.0, -6.0, 3.0)]);
    let mut interleaved_stage = CorrectionStage::with_bank(bank);
    let mut stereo_stage = CorrectionStage::with_bank(bank);
    let mut warm_interleaved = [0.0_f32; ALLOC_FRAMES * 2];
    let mut warm_left = [0.0_f32; ALLOC_FRAMES];
    let mut warm_right = [0.0_f32; ALLOC_FRAMES];
    for frame in 0..ALLOC_FRAMES {
        let value =
            0.4 * (2.0 * std::f32::consts::PI * 997.0 * frame as f32 / ALLOC_RATE as f32).sin();
        warm_interleaved[frame * 2] = value;
        warm_interleaved[frame * 2 + 1] = -value;
        warm_left[frame] = value;
        warm_right[frame] = -value;
    }
    for _ in 0..4 {
        interleaved_stage
            .process_interleaved_with_headroom(&mut warm_interleaved, false, -2.0, -1.0)
            .expect("warm interleaved");
        stereo_stage.process_stereo(&mut warm_left, &mut warm_right, false);
    }

    let mut blocks = alloc_signal_blocks(4, Some(1));
    let (mut left_blocks, mut right_blocks) = split_alloc_blocks(&blocks);
    assert_no_alloc(|| {
        for block in &mut blocks {
            interleaved_stage
                .process_interleaved_with_headroom(block, false, -2.0, -1.0)
                .expect("process interleaved");
        }
        for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
            stereo_stage.process_stereo(left, right, false);
        }
    });
}

#[test]
fn bank_changes_do_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let first = bank_with_bands(&[(80.0, 6.0, 2.0), (4_000.0, -12.0, 3.0)]);
    let second = bank_with_bands(&[(120.0, -12.0, 1.0), (2_000.0, 6.0, 6.0)]);
    let third = bank_with_bands(&[(60.0, -12.0, 4.0), (8_000.0, 6.0, 1.0)]);
    let second_id = second.build_id();
    let third_id = third.build_id();
    let mut stage = CorrectionStage::with_bank(first);
    let mut warm = alloc_signal_blocks(4, None);
    for block in &mut warm {
        stage
            .process_interleaved_with_headroom(block, false, 0.0, 0.0)
            .expect("warm");
    }
    let mut blocks = alloc_signal_blocks(6, Some(2));
    assert_no_alloc(|| {
        stage.set_bank(second);
        stage
            .process_interleaved_with_headroom(&mut blocks[0][..400], false, 0.0, 0.0)
            .expect("partial fade");
        stage.set_bank(third);
        assert_eq!(stage.bank().build_id(), second_id);
        assert_eq!(
            stage.pending_bank.map(|bank| bank.build_id()),
            Some(third_id)
        );
        for block in &mut blocks[1..] {
            stage
                .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                .expect("process fade");
        }
    });
    assert_eq!(stage.bank().build_id(), third_id);
    assert_eq!(stage.bank_mix, 1.0);
    assert!(stage.pending_bank.is_none());
}

#[test]
fn speaker_delay_changes_do_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let flat = CorrectionBank::flat(ALLOC_RATE);
    let delayed = flat.with_channel_delay_ms([1.0, 0.0]).expect("delay");
    let mut stage = CorrectionStage::with_bank(flat);
    let mut warm = alloc_signal_blocks(4, None);
    for block in &mut warm {
        stage
            .process_interleaved_with_headroom(block, false, 0.0, 0.0)
            .expect("warm");
    }
    let mut delayed_blocks = alloc_signal_blocks(4, Some(1));
    assert_no_alloc(|| {
        stage.set_bank(delayed);
        for block in &mut delayed_blocks {
            stage
                .process_interleaved_with_headroom(block, false, 0.0, 0.0)
                .expect("delayed");
        }
    });
    assert_eq!(
        stage.bank().latency_samples(),
        crate::FRACTIONAL_DELAY_LATENCY_SAMPLES
    );

    let flat_blocks = alloc_signal_blocks(4, Some(2));
    let (mut left_blocks, mut right_blocks) = split_alloc_blocks(&flat_blocks);
    assert_no_alloc(|| {
        stage.set_bank(flat);
        for (left, right) in left_blocks.iter_mut().zip(right_blocks.iter_mut()) {
            stage.process_stereo(left, right, false);
        }
    });
    assert_eq!(stage.bank().latency_samples(), 0);
}

#[test]
fn bypass_toggling_does_not_allocate_or_free() {
    use crate::test_alloc::assert_no_alloc;

    let bank = bank_with_bands(&[(80.0, 6.0, 2.0), (1_000.0, -3.0, 1.0)]);
    let mut stage = CorrectionStage::with_bank(bank);
    let mut warm = alloc_signal_blocks(2, None);
    for block in &mut warm {
        stage
            .process_interleaved_with_headroom(block, false, -1.5, -0.5)
            .expect("warm");
    }
    let mut blocks = alloc_signal_blocks(6, Some(2));
    assert_no_alloc(|| {
        for (index, block) in blocks.iter_mut().enumerate() {
            stage
                .process_interleaved_with_headroom(block, index % 2 == 1, -1.5, -0.5)
                .expect("bypass toggle");
        }
    });
}
