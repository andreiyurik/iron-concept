import starlight from '@astrojs/starlight';
import { defineConfig } from 'astro/config';

const guide = (label, name) => ({ label, slug: `guides/${name}` });
const spec = (label, name) => ({ label, slug: `specs/${name}` });

export default defineConfig({
  site: 'https://andreiyurik.github.io',
  base: '/iron-concept',
  trailingSlash: 'always',
  integrations: [
    starlight({
      title: 'IRON',
      description: 'Open-source SCADA as text in Git: tags, alarms, screens, PLC logic, and their tests, run by one program.',
      logo: { light: './src/assets/wordmark-light.svg', dark: './src/assets/wordmark-dark.svg', alt: 'IRON', replacesTitle: true },
      expressiveCode: { defaultProps: { frame: 'none' } },
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/andreiyurik/iron-concept' }],
      components: { Hero: './src/components/Hero.astro' },
      customCss: ['@fontsource-variable/hubot-sans/standard.css', './src/styles/site.css'],
      sidebar: [
        {
          label: 'Start',
          items: [
            { label: 'Why IRON', slug: 'vision/why' },
            guide('Your first project', 'first-project'),
            guide('Connect a device', 'connect-a-device'),
            guide('A pump, and ten more', 'a-pump-and-ten-more'),
            guide('Alarms and commands', 'alarms-and-commands'),
            guide('PLC logic', 'plc-logic'),
          ],
        },
        {
          label: 'Learn without a controller',
          items: [
            { label: 'About the course', slug: 'guides/learn' },
            guide('1. A blinking lamp', 'learn/1-a-blinking-lamp'),
            guide('2. Start and stop', 'learn/2-start-and-stop'),
            guide('3. A pit and a pump', 'learn/3-a-pit-and-a-pump'),
            guide('4. Protection', 'learn/4-protection'),
            guide('5. The pump station', 'learn/5-the-pump-station'),
          ],
        },
        {
          label: 'Run a site',
          items: [
            guide('Run it as a service', 'quickstart'),
            guide('Share a site', 'share-a-site'),
            guide('Backup and restore', 'backup'),
            guide('Alarms on your phone', 'telegram-notifications'),
            guide('Read the logs', 'reading-the-logs'),
            guide('Choose hardware', 'hardware'),
          ],
        },
        {
          label: 'Go further',
          items: [
            guide('Work with an AI agent', 'working-with-an-agent'),
            guide('Packages', 'packages'),
            guide('CODESYS and TwinCAT', 'codesys'),
            guide('Extend IRON', 'extend-iron'),
          ],
        },
        {
          label: 'Reference',
          items: [
            { label: 'What works today', slug: 'status' },
            { label: 'Glossary', slug: 'glossary' },
            spec('Commands of the CLI', 'cli'),
            spec('Tags', 'tag-model'),
            spec('Protocols and addresses', 'protocol-drivers'),
            spec('Expressions', 'expressions'),
            spec('Device types', 'device-types'),
            spec('Dashboards and mimics', 'visual-system'),
            spec('Commands to equipment', 'command-path'),
            spec('HTTP API', 'api'),
          ],
        },
        {
          label: 'How IRON is built',
          collapsed: true,
          items: [
            { label: 'Roadmap', slug: 'business/roadmap' },
            guide('Test first on IRON itself', 'tdd'),
            { label: 'Honest comparison', slug: 'vision/honest-comparison' },
            { label: 'Specifications', collapsed: true, items: [{ autogenerate: { directory: 'specs' } }] },
            { label: 'Decisions', collapsed: true, items: [{ autogenerate: { directory: 'decisions' } }] },
          ],
        },
      ],
    }),
  ],
});
