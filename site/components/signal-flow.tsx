const stages = [
  { id: 'apps', label: 'Apps' },
  { id: 'correction', label: 'Correction' },
  { id: 'tone', label: 'Tone' },
  { id: 'safety', label: 'Safety' },
  { id: 'output', label: 'Output' },
];

const horizontal = [
  { id: 'apps', label: 'Apps', x: 10, width: 100, textX: 60 },
  { id: 'correction', label: 'Correction', x: 150, width: 120, textX: 210 },
  { id: 'tone', label: 'Tone', x: 310, width: 100, textX: 360 },
  { id: 'safety', label: 'Safety', x: 450, width: 100, textX: 500 },
  { id: 'output', label: 'Output', x: 580, width: 90, textX: 625 },
];

const horizontalWires = [
  { x1: 110, x2: 150, cx: 128 },
  { x1: 270, x2: 310, cx: 290 },
  { x1: 410, x2: 450, cx: 432 },
  { x1: 550, x2: 580, cx: 565 },
];

const captions: Record<string, string> = {
  correction:
    'Your headphone file lives in the Correction stage. EQ and Safety still run after it.',
  tone: 'Target and EQ shape the sound in the Tone stage. Correction and Safety still run around it.',
  default: 'Every app follows one signal path: Apps, Correction, Tone, Safety, Output.',
};

export function SignalFlow({ active, caption }: { active?: string; caption?: string }) {
  const activeId = active?.toLowerCase();
  const text = caption ?? captions[activeId ?? ''] ?? captions.default;

  return (
    <div className="flow glass">
      <svg className="flow-h" viewBox="0 0 680 64" aria-hidden="true">
        {horizontalWires.map((wire, index) => (
          <g key={wire.x1}>
            <line className="wire" x1={wire.x1} y1="32" x2={wire.x2} y2="32" />
            <circle
              className={`dot dot-${index + 1}`}
              cx={wire.cx}
              cy="32"
              r="4"
            />
          </g>
        ))}
        {horizontal.map((node) => (
          <g
            key={node.id}
            className={`node${activeId === node.id ? ' hot' : ''}`}
          >
            <rect x={node.x} y="12" width={node.width} height="40" rx="20" />
            <text x={node.textX} y="37">
              {node.label}
            </text>
          </g>
        ))}
      </svg>

      <svg className="flow-v" viewBox="0 0 200 360" aria-hidden="true">
        {[0, 1, 2, 3].map((index) => (
          <g key={index}>
            <line className="wire" x1="100" y1={44 + index * 68} x2="100" y2={78 + index * 68} />
            <circle
              className={`dot dot-v-${index + 1}`}
              cx="100"
              cy={52 + index * 68}
              r="4"
            />
          </g>
        ))}
        {stages.map((stage, index) => (
          <g
            key={stage.id}
            className={`node${activeId === stage.id ? ' hot' : ''}`}
          >
            <rect x="30" y={10 + index * 68} width="140" height="40" rx="20" />
            <text x="100" y={35 + index * 68}>
              {stage.label}
            </text>
          </g>
        ))}
      </svg>

      <p>{text}</p>
    </div>
  );
}
