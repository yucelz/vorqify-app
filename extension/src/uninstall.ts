/** VS Code runs this when the extension was removed, at its next start. There is no `vscode` here. */
import { Agent } from './agent.ts';

void new Agent('').remove();
