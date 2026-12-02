//! Host-side implementation for the plugin metrics interface

use crate::plugin::rustpress::plugin::metrics::*;

const MAX_HISTOGRAM_SAMPLES: u64 = 10_000;

impl Host for super::super::PluginHostState {
    /// Emit a metric with the plugin ID as prefix
    /// The full metric name will be: "plugin_{plugin_id}_{name}"
    async fn emit(
        &mut self,
        name: String,
        metric_type: MetricType,
        value: MetricValue,
        labels: Vec<(String, String)>,
    ) -> Result<(), wasmtime::Error> {
        // Create the full metric name with plugin ID prefix
        // Clean the plugin ID to be valid for Prometheus metric names
        let clean_plugin_id = self.plugin_id.replace(".", "_").replace("-", "_");
        let full_name = format!("plugin_{}_{}", clean_plugin_id, name);

        // Host code is not covered by the plugin's CPU limit, so check inputs here
        let valid_name = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !s.starts_with(|c: char| c.is_ascii_digit())
        };
        let mut seen = std::collections::HashSet::new();
        let valid_labels =
            labels.len() <= 16 && labels.iter().all(|(k, _)| valid_name(k) && seen.insert(k));
        let valid_value = match &value {
            MetricValue::Histogram(h) => {
                h.sample_count <= MAX_HISTOGRAM_SAMPLES
                    && h.buckets.len() <= 100
                    && h.buckets.windows(2).all(|w| w[0].le < w[1].le)
            }
            _ => true,
        };
        if !valid_name(&full_name) || !valid_labels || !valid_value {
            tracing::warn!(
                "Plugin {} emitted an invalid metric {:?}",
                self.plugin_id,
                name
            );
            return Ok(());
        }

        // Convert labels to a more usable format
        // Clean label values to be valid for Prometheus
        let label_pairs: Vec<(&str, String)> = labels
            .iter()
            .map(|(k, v)| (k.as_str(), v.replace(".", "_").replace("-", "_")))
            .collect();

        // Emit the metric based on its type
        match (metric_type, value) {
            (MetricType::Counter, MetricValue::Counter(count)) => {
                let label_names: Vec<&str> = label_pairs.iter().map(|(k, _)| *k).collect();
                let counter = prometheus::register_counter_vec!(
                    &full_name,
                    "Plugin counter metric",
                    &label_names
                )
                .unwrap_or_else(|_| {
                    // If registration fails, try to get existing metric
                    prometheus::CounterVec::new(
                        prometheus::Opts::new(&full_name, "Plugin counter metric"),
                        &label_names,
                    )
                    .unwrap()
                });

                // Set the counter value
                let label_values: Vec<&str> = label_pairs.iter().map(|(_, v)| v.as_str()).collect();
                if let Ok(counter) = counter.get_metric_with_label_values(&label_values) {
                    counter.reset(); // Reset to 0 first
                    counter.inc_by(count as f64); // Then increment by the desired value
                }
            }

            (MetricType::Gauge, MetricValue::Gauge(gauge_value)) => {
                let label_names: Vec<&str> = label_pairs.iter().map(|(k, _)| *k).collect();
                let gauge = prometheus::register_gauge_vec!(
                    &full_name,
                    "Plugin gauge metric",
                    &label_names
                )
                .unwrap_or_else(|_| {
                    prometheus::GaugeVec::new(
                        prometheus::Opts::new(&full_name, "Plugin gauge metric"),
                        &label_names,
                    )
                    .unwrap()
                });

                let label_values: Vec<&str> = label_pairs.iter().map(|(_, v)| v.as_str()).collect();
                if let Ok(gauge) = gauge.get_metric_with_label_values(&label_values) {
                    gauge.set(gauge_value);
                }
            }

            (MetricType::Histogram, MetricValue::Histogram(histogram_metric)) => {
                // For histogram, we need to create a custom histogram with the provided buckets
                let label_names: Vec<&str> = label_pairs.iter().map(|(k, _)| *k).collect();
                let histogram = prometheus::register_histogram_vec!(
                    &full_name,
                    "Plugin histogram metric",
                    &label_names
                )
                .unwrap_or_else(|_| {
                    // Create histogram with custom buckets
                    let buckets: Vec<f64> = histogram_metric.buckets.iter().map(|b| b.le).collect();

                    prometheus::HistogramVec::new(
                        prometheus::HistogramOpts {
                            common_opts: prometheus::Opts::new(
                                &full_name,
                                "Plugin histogram metric",
                            ),
                            buckets,
                        },
                        &label_names,
                    )
                    .unwrap()
                });

                let label_values: Vec<&str> = label_pairs.iter().map(|(_, v)| v.as_str()).collect();
                if let Ok(histogram) = histogram.get_metric_with_label_values(&label_values) {
                    // For histogram, we need to simulate observations
                    // Since Prometheus histograms don't allow direct setting of values,
                    // we'll observe the sample_sum divided by sample_count as an approximation
                    if histogram_metric.sample_count > 0 {
                        let average =
                            histogram_metric.sample_sum / histogram_metric.sample_count as f64;
                        for _ in 0..histogram_metric.sample_count {
                            histogram.observe(average);
                        }
                    }
                }
            }

            // Mismatched metric type and value
            _ => {
                tracing::warn!(
                    "Plugin {} emitted metric {} with mismatched type {:?} and value type",
                    self.plugin_id,
                    full_name,
                    metric_type
                );
            }
        }

        Ok(())
    }
}
