//! Prometheus metrics for plugins

use super::error;
use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::metrics::*;
use crate::plugin::rustpress::plugin::types::Error;
use prometheus::{CounterVec, GaugeVec, HistogramOpts, HistogramVec, Opts};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

const MAX_METRICS_PER_PLUGIN: usize = 50;
const MAX_SERIES_PER_METRIC: usize = 1000;
const MAX_LABELS: usize = 16;
const MAX_TEXT_BYTES: usize = 128;

type Labels = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Operation {
    CounterAdd,
    GaugeSet,
    HistogramObserve,
}

enum Metric {
    Counter(CounterVec),
    Gauge(GaugeVec),
    Histogram(HistogramVec),
}

struct Entry {
    plugin_id: String,
    operation: Operation,
    labels: Vec<String>,
    metric: Metric,
    /// Label values seen so far. Each combination uses memory until restart.
    series: HashSet<Vec<String>>,
}

/// Metrics outlive the plugin instance that created them
static METRICS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Mutex::default);

impl Host for PluginHostState {
    async fn counter_add(
        &mut self,
        name: String,
        value: f64,
        labels: Labels,
    ) -> wasmtime::Result<Result<(), Error>> {
        Ok(record(&self.plugin_id, Operation::CounterAdd, &name, value, labels))
    }

    async fn gauge_set(
        &mut self,
        name: String,
        value: f64,
        labels: Labels,
    ) -> wasmtime::Result<Result<(), Error>> {
        Ok(record(&self.plugin_id, Operation::GaugeSet, &name, value, labels))
    }

    async fn histogram_observe(
        &mut self,
        name: String,
        value: f64,
        labels: Labels,
    ) -> wasmtime::Result<Result<(), Error>> {
        Ok(record(&self.plugin_id, Operation::HistogramObserve, &name, value, labels))
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TEXT_BYTES
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn record(
    plugin_id: &str,
    operation: Operation,
    name: &str,
    value: f64,
    mut labels: Labels,
) -> Result<(), Error> {
    let invalid = |message: &str| error("invalid-argument", format!("Metric {name:?}: {message}"));

    if !valid_name(name) {
        return Err(invalid("names may contain only letters, digits and _"));
    }
    if !value.is_finite() || (operation == Operation::CounterAdd && value < 0.0) {
        return Err(invalid("invalid value"));
    }
    labels.sort();
    if labels.len() > MAX_LABELS
        || labels.windows(2).any(|pair| pair[0].0 == pair[1].0)
        || labels.iter().any(|(k, v)| {
            !valid_name(k) || k.starts_with("__") || k == "le" || v.len() > MAX_TEXT_BYTES
        })
    {
        return Err(invalid("invalid labels"));
    }

    let prefix = plugin_id.replace(|c: char| !c.is_ascii_alphanumeric(), "_");
    let full_name = format!("plugin_{prefix}_{name}");
    let (names, values): (Vec<String>, Vec<String>) = labels.into_iter().unzip();

    let mut metrics = METRICS.lock().unwrap_or_else(|e| e.into_inner());
    if !metrics.contains_key(&full_name) {
        let used = metrics.values().filter(|m| m.plugin_id == plugin_id).count();
        if used >= MAX_METRICS_PER_PLUGIN {
            return Err(invalid("this plugin has too many metrics"));
        }
        let metric = register(operation, &full_name, &names)
            .map_err(|e| error("failed", format!("Metric {name:?}: {e}")))?;
        metrics.insert(
            full_name.clone(),
            Entry {
                plugin_id: plugin_id.to_string(),
                operation,
                labels: names.clone(),
                metric,
                series: HashSet::new(),
            },
        );
    }

    let entry = metrics.get_mut(&full_name).expect("inserted above");
    if entry.plugin_id != plugin_id || entry.operation != operation || entry.labels != names {
        return Err(invalid("already used with a different type or labels"));
    }
    if !entry.series.contains(&values) {
        if entry.series.len() >= MAX_SERIES_PER_METRIC {
            return Err(invalid("too many different label values"));
        }
        entry.series.insert(values.clone());
    }
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    match &entry.metric {
        Metric::Counter(m) => m.with_label_values(&values).inc_by(value),
        Metric::Gauge(m) => m.with_label_values(&values).set(value),
        Metric::Histogram(m) => m.with_label_values(&values).observe(value),
    }
    Ok(())
}

fn register(operation: Operation, name: &str, labels: &[String]) -> prometheus::Result<Metric> {
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let help = "Plugin metric";
    Ok(match operation {
        Operation::CounterAdd => {
            let metric = CounterVec::new(Opts::new(name, help), &labels)?;
            prometheus::register(Box::new(metric.clone()))?;
            Metric::Counter(metric)
        }
        Operation::GaugeSet => {
            let metric = GaugeVec::new(Opts::new(name, help), &labels)?;
            prometheus::register(Box::new(metric.clone()))?;
            Metric::Gauge(metric)
        }
        Operation::HistogramObserve => {
            let metric = HistogramVec::new(HistogramOpts::new(name, help), &labels)?;
            prometheus::register(Box::new(metric.clone()))?;
            Metric::Histogram(metric)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(name: &str, value: f64, label: &str) -> Result<(), Error> {
        let labels = vec![("model".to_string(), label.to_string())];
        record("test.metrics", Operation::CounterAdd, name, value, labels)
    }

    #[test]
    fn counters_accumulate_across_calls() {
        add("total", 2.0, "a").unwrap();
        add("total", 3.0, "a").unwrap();
        let families = prometheus::gather();
        let family = families
            .iter()
            .find(|f| f.get_name() == "plugin_test_metrics_total")
            .unwrap();
        assert_eq!(family.get_metric()[0].get_counter().get_value(), 5.0);
    }

    #[test]
    fn invalid_metrics_are_rejected() {
        assert!(add("bad name", 1.0, "a").is_err());
        assert!(add("negative", -1.0, "a").is_err());
        assert!(add("nan", f64::NAN, "a").is_err());
        add("typed", 1.0, "a").unwrap();
        assert!(record("test.metrics", Operation::GaugeSet, "typed", 1.0, vec![]).is_err());
        for i in 0..MAX_SERIES_PER_METRIC {
            add("series", 1.0, &i.to_string()).unwrap();
        }
        assert!(add("series", 1.0, "one more").is_err());
        assert!(add("series", 1.0, "0").is_ok());
    }
}
