import { computed } from 'vue';
import { BoxItem, StatusItem } from '@/types';

interface Props {
  server: StatusItem | BoxItem;
}

export default (props: Props) => {
  const getStatus = computed((): boolean => props.server.online4 || props.server.online6);

  // Modified in this fork: a missing field or a zero total is "no data" (null, shown as —),
  // not 100% or NaN%; a real 0 stays 0%.
  const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
  const pct = (used: unknown, total: unknown): number | null =>
    (num(used) && num(total) && total > 0 ? Math.min(100, Math.max(0, Math.round(used / total * 100))) : null);

  const getCpuStatus = computed((): number | null => pct((props.server as StatusItem).cpu, 100));

  const getRAMStatus = computed((): number | null =>
    pct((props.server as StatusItem).memory_used, (props.server as StatusItem).memory_total));

  const getHDDStatus = computed((): number | null =>
    pct((props.server as StatusItem).hdd_used, (props.server as StatusItem).hdd_total));

  const pctText = computed(() => (v: number | null): string => (v === null ? '—' : `${v}%`));
  const barWidth = computed(() => (v: number | null): string => `${v === null ? 0 : v}%`);
  const fixed = computed(() => (v: unknown, digits = 2): string => (num(v) ? v.toFixed(digits) : '—'));

  const getProcessBarStatus = computed(() => (data: number | null) => {
    if (data === null) return 'disabled';
    if (data > 90) return 'error';
    else if (data > 70) return 'warning';
    else return 'success';
  });

  const tableRowByteConvert = computed(() => (data: number): string => {
    if (!num(data)) return '—';
    if (data < 1024) return data.toFixed(0) + 'B';
    else if (data < 1024 * 1024) return (data / 1024).toFixed(0) + 'K';
    else if (data < 1024 * 1024 * 1024) return (data / 1024 / 1024).toFixed(1) + 'M';
    else if (data < 1024 * 1024 * 1024 * 1024) return (data / 1024 / 1024 / 1024).toFixed(2) + 'G';
    else return (data / 1024 / 1024 / 1024 / 1024).toFixed(2) + 'T';
  });

  const expandRowByteConvert = computed(() => (data: number): string => {
    if (!num(data)) return '—';
    if (data < 1024) return data.toFixed(0) + ' B';
    else if (data < 1024 * 1024) return (data / 1024).toFixed(2) + ' KiB';
    else if (data < 1024 * 1024 * 1024) return (data / 1024 / 1024).toFixed(2) + ' MiB';
    else if (data < 1024 * 1024 * 1024 * 1024) return (data / 1024 / 1024 / 1024).toFixed(2) + ' GiB';
    else return (data / 1024 / 1024 / 1024 / 1024).toFixed(2) + ' TiB';
  });

  return {
    getStatus,
    getCpuStatus,
    getRAMStatus,
    getHDDStatus,
    getProcessBarStatus,
    pctText,
    barWidth,
    fixed,
    tableRowByteConvert,
    expandRowByteConvert
  };
};
