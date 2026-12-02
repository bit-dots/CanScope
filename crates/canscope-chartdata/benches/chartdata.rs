use canscope_chartdata::{
    ChartDataStore, MemoryBudget, Precision, SeriesKey, SeriesMeta, WindowData, WindowRequest,
};
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

fn key(index: u32) -> SeriesKey {
    SeriesKey {
        bus_id: 0,
        can_id: index,
        is_extended: false,
        signal_name: format!("signal-{index}").into_boxed_str(),
    }
}

fn bench_append(c: &mut Criterion) {
    let mut group = c.benchmark_group("append_batch");
    for sample_count in [1_000, 10_000] {
        group.throughput(Throughput::Elements(sample_count as u64));
        group.bench_with_input(
            BenchmarkId::from_parameter(sample_count),
            &sample_count,
            |b, &sample_count| {
                let samples: Vec<(f64, f32)> = (0..sample_count)
                    .map(|index| (index as f64 / 100.0, index as f32))
                    .collect();

                b.iter_batched(
                    || {
                        let store =
                            ChartDataStore::new(MemoryBudget::with_limit(512 * 1024 * 1024));
                        let key = key(1);
                        store
                            .register(
                                key.clone(),
                                SeriesMeta {
                                    unit: "m/s".into(),
                                    physical_min: None,
                                    physical_max: None,
                                    precision: Precision::F32,
                                },
                            )
                            .unwrap();
                        (store, key)
                    },
                    |(store, key)| {
                        store
                            .append_batch(std::slice::from_ref(&(key, samples.clone())))
                            .unwrap();
                    },
                    BatchSize::SmallInput,
                );
            },
        );
    }
    group.finish();
}

fn bench_window(c: &mut Criterion) {
    let store = ChartDataStore::new(MemoryBudget::with_limit(512 * 1024 * 1024));
    let mut keys = Vec::new();
    for index in 0..100 {
        let key = key(index);
        store
            .register(
                key.clone(),
                SeriesMeta {
                    unit: "".into(),
                    physical_min: None,
                    physical_max: None,
                    precision: Precision::F32,
                },
            )
            .unwrap();
        let samples: Vec<(f64, f32)> = (0..10_000)
            .map(|sample| (sample as f64 / 100.0, (sample % 100) as f32))
            .collect();
        store
            .append_batch(std::slice::from_ref(&(key.clone(), samples)))
            .unwrap();
        keys.push(key);
    }

    let mut out = WindowData::default();
    let request = WindowRequest {
        series: &keys,
        t0: 0.0,
        t1: 100.0,
        max_points_per_series: 2_000,
        level: None,
    };

    c.bench_function("query_window_100_series", |b| {
        b.iter(|| store.query_window(&request, &mut out).unwrap());
    });
}

criterion_group!(benches, bench_append, bench_window);
criterion_main!(benches);
