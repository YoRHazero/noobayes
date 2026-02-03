import typer

from pathlib import Path
from jinja2 import Template

from rich.console import Console
from rich.progress import Progress, SpinnerColumn, TextColumn, BarColumn, TaskProgressColumn
from rich.prompt import Confirm
from rich.panel import Panel

import tomllib

# Use tomli_w for writing
import tomli_w

from noobuild.config import load_config, get_bpass_z_string, get_age_index
from noobuild.utils import format_float_adaptive





console = Console()

app = typer.Typer(help="NOOB-SED Build Tool")

@app.command()
def init(
    output: Path = typer.Option(Path("config.toml"), help="Output path for the config file"),
    all_values: bool = typer.Option(False, "--all", help="Populate all BPASS values (ages and metallicities)")
):
    """
    Initialize a new noobuild configuration file.
    """
    if output.exists():
        if not Confirm.ask(f"[yellow]File {output} already exists. Overwrite?[/yellow]"):
             raise typer.Abort()
    
    # Load template
    template_dir = Path(__file__).parent.parent / "templates"
    template_path = template_dir / "config.toml.j2"
    
    if not template_path.exists():
        console.print(f"[bold red]Error:[/bold red] Template not found at {template_path}")
        raise typer.Exit(1)
        
    # Prepare defaults
    if all_values:
        from noobuild.constants import BPASS_METALLICITIES, BPASS_LOG_AGES
        defaults = {
            "metallicities": BPASS_METALLICITIES,
            "log_ages": BPASS_LOG_AGES
        }
    else:
        defaults = {
            "metallicities": [0.014],
            "log_ages": [7.0]
        }
        
    # Render
    with open(template_path, "r") as f:
        tmpl = Template(f.read())
        
    content = tmpl.render(**defaults)
    
    with open(output, "w") as f:
        f.write(content)
        
    console.print(f"[green]Initialized configuration at {output}[/green]")
    if all_values:
        console.print("[blue]Populated with ALL BPASS parameter values.[/blue]")


@app.command()
def build(
    config_path: Path = typer.Option(Path("config.toml"), help="Path to config file"),
    force: bool = typer.Option(False, "--force", "-f", help="Overwrite existing output directory"),
):
    """
    Validate config and generate input files for Cloudy.
    Creates job_list.toml.
    """
    console.rule("[bold blue]Noobuild: Build Phase[/bold blue]")
    console.print(f"Loading config from [bold]{config_path}[/bold]...")
    try:
        config = load_config(config_path)
    except Exception as e:
        console.print(f"[bold red]Error loading config:[/bold red] {e}")
        raise typer.Exit(1)
        
    # Setup Paths
    bpass_path = Path(config["bpass_path"])
    output_path = Path(config["output_path"])
    
    if output_path.exists() and not force:
        if not Confirm.ask(f"[yellow]Output directory {output_path} exists. Overwrite contents?[/yellow]"):
             raise typer.Abort()
        
    # Normalize to lists to support single values or lists in config
    metallicities = config["metallicities"]
    if not isinstance(metallicities, list): metallicities = [metallicities]
    
    log_ages = config["log_ages"]
    if not isinstance(log_ages, list): log_ages = [log_ages]
    
    log_us = config["log_us"]
    if not isinstance(log_us, list): log_us = [log_us]
    
    hden = config["hden"]
    if not isinstance(hden, list): hden = [hden]
    
    total_models = len(metallicities) * len(log_ages) * len(log_us) * len(hden)
    
    # Estimate Disk Usage (Heuristic based on BPASS C3K lines)
    # .sed file: ~2.5 MB (Input)
    # .in file: ~1 KB (Input)
    # .out file: ~0.3 MB (Output)
    # .cont file: ~3.0 MB (Output)
    # Total per model: ~6 MB
    est_size_mb = total_models * 6.0
    est_size_gb = est_size_mb / 1024.0
    
    # Estimate HDF5 Grid Size
    # Harvester resamples to 100,000 wavelength points, stored as f32 (4 bytes).
    # Size = N_models * 100,000 * 4 bytes
    est_h5_mb = total_models * 100000 * 4 / (1024 * 1024)
    est_h5_gb = est_h5_mb / 1024.0
    
    console.print(f"Generating [bold cyan]{total_models}[/bold cyan] models...")
    console.print(f"Estimated Total Disk Usage: [bold yellow]{est_size_gb:.2f} GB[/bold yellow] (Inputs + Outputs)")
    console.print(f"Estimated Final HDF5 Size:  [bold green]{est_h5_gb:.2f} GB[/bold green]")
    
    jobs = []
    template_dir = Path(__file__).parent.parent / "templates"
    
    console.print("[bold green]Using Rust Generator[/bold green]")
    from noobuild.generator import GridGenerator
    gen = GridGenerator(template_dir, output_path, bpass_path)
    
    with console.status("[bold green]Generating grid with Rust (Multithreaded)...[/bold green]"):
        try:
            # Rust returns list of generated input paths
            # But it doesn't return metadata objects currently. 
            # We can iterate the cartesian product here just to building the job list, 
            # OR update rust to return structured data.
            # Simplest: call rust to create files, then recreate the job metadata loop here (cheap).
            _ = gen.generate_batch(metallicities, log_ages, log_us, hden)
        except Exception as e:
            console.print(f"[bold red]Rust Generation Failed:[/bold red] {e}")
            raise typer.Exit(1)
    
    # Build Job List Wrapper (Files already exist)
    # We just need to reconstruct the metadata for job_list.toml
    # This loop is instant compared to generation
    with Progress(
        SpinnerColumn(),
        TextColumn("[progress.description]{task.description}"),
        console=console
    ) as progress:
        task = progress.add_task("Building Job List...", total=total_models)
        for z in metallicities:
            z_key = get_bpass_z_string(z)
            for log_age in log_ages:
                age_idx = get_age_index(log_age)
                for log_u in log_us:
                    for hd in hden:
                        # Consistency check: Reconstruct name and verify file
                        u_str = format_float_adaptive(float(log_u))
                        h_str = format_float_adaptive(float(hd))
                        run_name = f"{z_key}_age{age_idx}_u{u_str}_hden{h_str}"
                        in_path = output_path / "in" / f"{run_name}.in"
                        out_dir = output_path / "out"
                        
                        if not in_path.exists():
                            console.print(f"[red]Warning: Expected file {in_path} missing![/red]")
                            
                        job_entry = {
                            "input_path": str(in_path.resolve()),
                            "output_dir": str(out_dir.resolve()),
                            "run_name": run_name,
                            "metadata": {
                                "metallicity": z,
                                "log_age": log_age,
                                "log_u": log_u,
                                "hden": hd
                            }
                        }
                        jobs.append(job_entry)
                        progress.advance(task)

    # Write Job List
    job_list_path = output_path / "job_list.toml"
    with open(job_list_path, "wb") as f:
        tomli_w.dump({"jobs": jobs}, f)
        
    console.print(Panel(f"Build complete. Job list written to [bold]{job_list_path}[/bold]", title="Success", style="green"))




@app.command()
def run(
    config_path: Path = typer.Option(Path("config.toml"), help="Path to config file"),
    job_list: Path = typer.Option(None, help="Path to job_list.toml. Defaults to output_path/job_list.toml"),
    force: bool = typer.Option(False, "--force", "-f", help="Force re-run of all jobs, ignoring existing outputs"),
):
    """
    Execute Cloudy simulations defined in job_list.toml.
    """
    console.rule("[bold magenta]Noobuild: Run Phase[/bold magenta]")
    # Load config for execution settings
    try:
        config = load_config(config_path)
    except Exception as e:
        console.print(f"[bold red]Error loading config:[/bold red] {e}")
        raise typer.Exit(1)

    cloudy_exe = config.get("cloudy_exe", "cloudy")
    n_jobs = config.get("n_jobs", 1)
    
    # Determine job list path
    if job_list is None:
        output_path = Path(config["output_path"])
        job_list = output_path / "job_list.toml"
        
    if not job_list.exists():
        console.print(f"[bold red]Job list not found at {job_list}.[/bold red] Run 'build' first.")
        raise typer.Exit(1)
        
    console.print(f"Running jobs from [bold]{job_list}[/bold] using [bold cyan]{n_jobs}[/bold cyan] workers (Rust)...")
    
    try:
        from noobuild import _noobuild
        # Rust handles loading manifest, filtering completed jobs, and showing progress bar
        results = _noobuild.run_jobs(str(job_list), cloudy_exe, n_jobs, force)
        
        # results is a list of (success: bool, message: str)
        success_count = sum(1 for r in results if r[0])
        fail_count = sum(1 for r in results if not r[0])
        
        # Print failures
        for success, msg in results:
            if not success:
               console.print(f"[red]{msg}[/red]")
               
        if len(results) == 0:
            console.print("[green]All jobs already completed or empty manifest.[/green]")
        else:
            console.print(f"Run complete. Success: [green]{success_count}[/green], Failed: [red]{fail_count}[/red]")
            
        if fail_count > 0:
            raise typer.Exit(1)
            
    except ImportError:
         console.print("[bold red]Error:[/bold red] Rust extension '_noobuild' not found.")
         raise typer.Exit(1)
    except Exception as e:
         console.print(f"[bold red]Run Failed:[/bold red] {e}")
         raise typer.Exit(1)

@app.command()
def harvest(
    config_path: Path = typer.Option(Path("config.toml"), help="Path to config file"),
    output_name: str = typer.Option("grid.h5", help="Output HDF5 filename")
):
    """
    Harvest results into HDF5 grid.
    """
    console.rule("[bold yellow]Noobuild: Harvest Phase[/bold yellow]")
    # Load config
    try:
        config = load_config(config_path)
    except Exception as e:
        console.print(f"[bold red]Error loading config:[/bold red] {e}")
        raise typer.Exit(1)

    output_path = Path(config["output_path"])
    job_list_path = output_path / "job_list.toml"
    output_h5 = output_path / output_name
    
    if not job_list_path.exists():
        console.print(f"[bold red]Job list not found at {job_list_path}.[/bold red] Run 'build' first.")
        raise typer.Exit(1)
        
    console.print(f"Harvesting data from [bold]{job_list_path}[/bold] to [bold]{output_h5}[/bold]...")
    
    try:
        from noobuild import _noobuild
        with console.status("[bold green]Processing data (this uses Rust)...[/bold green]"):
            _noobuild.harvest_data(str(job_list_path), str(output_h5))
        console.print(Panel(f"Harvest complete. Data saved to [bold]{output_h5}[/bold]", title="Success", style="green"))
    except ImportError:
        console.print("[bold red]Error:[/bold red] Rust extension '_noobuild' not found. Ensure it is installed.")
        raise typer.Exit(1)
    except Exception as e:
        console.print(f"[bold red]Harvest failed:[/bold red] {e}")
        raise typer.Exit(1)

if __name__ == "__main__":
    app()
